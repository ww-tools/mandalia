//! One installation in containers: its volume, its kernel, sometimes a worker of its own with
//! a volume of its own, and the calls a script would make. Everything it makes is removed
//! again.

use domain::model::attempt::Outcome;
use domain::names::{ENV_PREFIX, PRODUCT};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};
use store::{Durability, EventQuery, Options as StoreOptions, Store};
use wire::{Client, ClientLimits, Method, Outgoing, Target};

const PORT: u16 = 7700;
const WORKER_PORT: u16 = 7701;
const PROJECT: &str = "hello";

/// What `build/e2e.sh` tells the tests.
#[derive(Clone)]
pub struct Suite {
    pub kernel_image: String,
    pub step_image: String,
    pub network: String,
    /// The start of the name of everything this run makes.
    pub run: String,
    pub sample: PathBuf,
    /// How long the chaos run lasts; the scenarios do not run then.
    pub chaos_minutes: Option<u64>,
}

pub fn suite_for_chaos() -> Option<Suite> {
    suite_from(|name| std::env::var(format!("{ENV_PREFIX}E2E_{name}")).ok())
}

/// None when the stage did not start the tests. Within the stage nothing may be missing: a test
/// that quietly did nothing would pass.
fn suite_from(look: impl Fn(&str) -> Option<String>) -> Option<Suite> {
    let told = |name: &str| look(name).filter(|v| !v.is_empty());
    let run = told("RUN")?;
    let needed = |name: &str| told(name).unwrap_or_else(|| panic!("the stage named no {name}"));
    let suite = Suite {
        kernel_image: needed("KERNEL_IMAGE"),
        step_image: needed("STEP_IMAGE"),
        network: needed("NETWORK"),
        run,
        sample: PathBuf::from(needed("SAMPLE")),
        chaos_minutes: told("CHAOS_MINUTES").map(|m| m.parse().expect("a number of minutes")),
    };
    Some(suite)
}

/// The suite for a scenario: none when this is an ordinary test run or a chaos run.
pub fn suite() -> Option<Suite> {
    suite_for_chaos().filter(|s| s.chaos_minutes.is_none())
}

pub fn now_seconds() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn run(program: &str, args: &[&str], input: &str) -> Result<String, String> {
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("{program}: {e}"))?;
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .map_err(|e| e.to_string())?;
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        let why = String::from_utf8_lossy(&out.stderr).into_owned();
        Err(format!("{program} {args:?}: {why}"))
    }
}

pub fn docker(args: &[&str]) -> String {
    run("docker", args, "").unwrap()
}

/// The engine's events from now on, gathered as they happen: the engine keeps only the
/// last few hundred, so asking afterwards can miss some when the computer is busy.
pub struct Watch {
    child: Child,
    lines: thread::JoinHandle<Vec<Value>>,
}

impl Watch {
    pub fn start() -> Watch {
        let since = now_seconds().to_string();
        let mut child = Command::new("docker")
            .args(["events", "--since", &since, "--format", "{{json .}}"])
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let out = child.stdout.take().unwrap();
        let lines = thread::spawn(move || {
            BufReader::new(out)
                .lines()
                .map_while(Result::ok)
                .filter_map(|l| serde_json::from_str(&l).ok())
                .collect()
        });
        Watch { child, lines }
    }

    /// Everything seen, after a moment for the last events to arrive.
    pub fn stop(mut self) -> Vec<Value> {
        thread::sleep(Duration::from_secs(2));
        let _ = self.child.kill();
        let _ = self.child.wait();
        self.lines.join().unwrap()
    }
}

pub fn wait_until<T>(what: &str, most: Duration, mut look: impl FnMut() -> Option<T>) -> T {
    let until = Instant::now() + most;
    loop {
        if let Some(found) = look() {
            return found;
        }
        assert!(Instant::now() < until, "gave up waiting for {what}");
        thread::sleep(Duration::from_millis(400));
    }
}

/// Practice scripts.
pub mod scripted {
    use serde_json::{Value, json};

    pub fn done(summary: &str) -> Value {
        let result = json!({"outcome": "done", "summary": summary, "plain_summary": summary});
        json!({ "result": result.to_string() })
    }

    /// Writes a note after waiting.
    pub fn slow(ticket: &str, seconds: u32) -> Value {
        json!({"ticket": ticket, "role": "implement", "script": {
            "wait_seconds": seconds,
            "files": [[format!("work/{ticket}.txt"), "a note\n"]],
            "commit": format!("note for {ticket}"),
            "ending": done("Added a note."),
        }})
    }

    /// Leaves a check that says nothing and never ends.
    pub fn hanging_check(ticket: &str) -> Value {
        json!({"ticket": ticket, "role": "implement", "script": {
            "files": [["check.sh", "exec sleep 100000\n"]],
            "commit": format!("a check that hangs, for {ticket}"),
            "ending": done("Changed the check."),
        }})
    }

    pub fn commits_and_hangs(ticket: &str) -> Value {
        json!({"ticket": ticket, "role": "implement", "script": {
            "files": [[format!("work/{ticket}.txt"), "kept\n"]],
            "commit": "unpushed work",
            "ending": "hang",
        }})
    }
}

/// How one installation is set up.
#[derive(Default)]
pub struct Options {
    /// Settings given by the environment: the part after the prefix, and the value.
    pub env: Vec<(&'static str, &'static str)>,
    /// The work runs on a worker in a container of its own.
    pub remote: bool,
}

impl Options {
    pub fn remote() -> Options {
        Options {
            env: Vec::new(),
            remote: true,
        }
    }
}

pub struct World {
    pub name: String,
    volume: String,
    suite: Suite,
    env: Vec<String>,
    client: Client,
    token: String,
    remote: bool,
}

impl World {
    pub fn start(suite: &Suite, scenario: &str, options: &Options) -> World {
        let name = format!("{}-{scenario}", suite.run);
        let volume = format!("{name}-data");
        let mut settings: BTreeMap<&str, String> = BTreeMap::from([
            ("INSTANCE__NAME", name.clone()),
            ("PROJECTS__HOME", "/projects".to_string()),
            ("RUNNER__BUILTIN__STEP_IMAGE", suite.step_image.clone()),
            ("RUNNER__BUILTIN__SCRIPTS", "/data/scripts".to_string()),
        ]);
        for (key, value) in &options.env {
            settings.insert(key, (*value).to_string());
        }
        if options.remote {
            settings.insert("RUNNER__BUILTIN__ENABLED", "false".to_string());
            settings.insert("INSTANCE__RUNNER_LISTEN", format!("0.0.0.0:{WORKER_PORT}"));
        }
        let env = settings
            .into_iter()
            .map(|(k, v)| format!("{ENV_PREFIX}{k}={v}"))
            .collect();
        // These limits end a call that hangs; they say nothing about speed. On a computer busy
        // with other builds a connection has taken longer than the usual five seconds.
        let client = Client::new(ClientLimits {
            connect: Duration::from_secs(30),
            total: Duration::from_secs(30),
            ..ClientLimits::default()
        })
        .unwrap();
        let mut world = World {
            name,
            volume,
            suite: suite.clone(),
            env,
            client,
            token: String::new(),
            remote: options.remote,
        };
        world.install();
        world
    }

    /// The worker's own volume; the kernel's is not given to it.
    fn worker_volume(&self) -> String {
        format!("{}-worker-data", self.name)
    }

    /// A container of the product that stays, on `volume`: `more` follows the image.
    fn detached(&self, name: &str, volume: &str, more: &[&str]) {
        let data = format!("{volume}:/data");
        // Its step containers mount folders of its own volume.
        let mounted = format!("{ENV_PREFIX}RUNNER__BUILTIN__DATA_VOLUME={volume}");
        let mut args = vec!["run", "-d", "--init", "--name", name];
        args.extend(["--network", &self.suite.network]);
        args.extend(["-v", &data]);
        args.extend(["-v", "/var/run/docker.sock:/var/run/docker.sock"]);
        for pair in &self.env {
            args.extend(["-e", pair]);
        }
        args.extend(["-e", &mounted]);
        args.push(&self.suite.kernel_image);
        args.extend(more);
        docker(&args);
    }

    /// Writes a file into the worker's volume before the worker is there.
    fn prepare_worker(&self, token: &str) {
        let volume = self.worker_volume();
        docker(&["volume", "create", &volume]);
        let data = format!("{volume}:/data");
        let name = format!("{}-prepare", self.name);
        // Through the standard input, so that the key is in no command line.
        run(
            "docker",
            &[
                "run",
                "--rm",
                "-i",
                "--name",
                &name,
                "--network",
                "none",
                "-v",
                &data,
                "--entrypoint",
                "sh",
                &self.suite.kernel_image,
                "-c",
                "mkdir -p /data/scripts && umask 077 && cat > /data/worker-token",
            ],
            token,
        )
        .unwrap();
    }

    fn install(&mut self) {
        docker(&["volume", "create", &self.volume]);
        let data = format!("{}:/data", self.volume);
        let setup = format!("{}-setup", self.name);
        docker(&[
            "run",
            "--rm",
            "--name",
            &setup,
            "--network",
            "none",
            "-v",
            &data,
            &self.suite.kernel_image,
            "setup",
            "--defaults",
            "--data-root",
            "/data",
        ]);
        self.detached(&self.name, &self.volume, &[]);
        self.ready();
        self.exec(&["mkdir", "-p", "/projects", "/data/scripts"]);
        let scratch = scratch(&self.name);
        let folder = scratch.join(PROJECT);
        copy_folder(&self.suite.sample, &folder);
        for args in [
            &["init", "-q", "--initial-branch=main"][..],
            &["add", "-A"],
            &[
                "-c",
                "user.name=e2e",
                "-c",
                "user.email=e2e@localhost",
                "commit",
                "-qm",
                "start",
            ],
        ] {
            let at = folder.display().to_string();
            run("git", &[&["-C", &at][..], args].concat(), "").unwrap();
        }
        let to = format!("{}:/projects/{PROJECT}", self.name);
        docker(&["cp", &folder.display().to_string(), &to]);
        let _ = std::fs::remove_dir_all(scratch);
        let body = json!({"source": {"kind": "folder", "path": format!("/projects/{PROJECT}")}});
        self.post("/api/v1/projects", Some(&body));
        if self.remote {
            let made = self.post("/api/v1/runners/tokens", None);
            self.prepare_worker(made["token"].as_str().unwrap());
            self.detached(
                &self.worker(),
                &self.worker_volume(),
                &[
                    "runner",
                    "--kernel",
                    &format!("{}:{WORKER_PORT}", self.name),
                    "--token-file",
                    "/data/worker-token",
                    "--data-root",
                    "/data",
                ],
            );
        }
    }

    pub fn worker_name(&self) -> String {
        self.worker()
    }

    fn worker(&self) -> String {
        format!("{}-worker", self.name)
    }

    pub fn kill_kernel(&self) {
        docker(&["kill", &self.name]);
    }

    pub fn start_kernel(&mut self) {
        docker(&["start", &self.name]);
        self.ready();
    }

    pub fn kill_worker(&self) {
        docker(&["kill", &self.worker()]);
    }

    pub fn start_worker(&self) {
        docker(&["start", &self.worker()]);
    }

    /// Asks a container to stop the ordinary way and gives how it ended and how long that
    /// took.
    pub fn docker_stop(&self, name: &str) -> (String, Duration) {
        let began = Instant::now();
        docker(&["stop", "-t", "60", name]);
        let took = began.elapsed();
        (docker(&["wait", name]).trim().to_string(), took)
    }

    fn target(&self) -> Target {
        Target::http(&self.name, PORT)
    }

    fn ready(&mut self) {
        let target = self.target();
        wait_until("the kernel to be ready", Duration::from_secs(90), || {
            let reply = self.client.send(&target, Outgoing::get("/readyz")).ok()?;
            (reply.status == 200).then_some(())
        });
        let token = self.exec(&["cat", "/data/secrets/admin-token"]);
        self.token = token.trim().to_string();
    }

    fn call(&self, method: Method, path: &str, body: Option<&Value>) -> Result<Value, String> {
        let mut request = Outgoing::get(path);
        request.method = method;
        request
            .headers
            .add("authorization", format!("Bearer {}", self.token));
        if let Some(body) = body {
            request.headers.add("content-type", "application/json");
            request.body = body.to_string().into_bytes();
        }
        let reply = self
            .client
            .send(&self.target(), request)
            .map_err(|e| format!("{path}: {e}"))?;
        let said: Value = serde_json::from_slice(&reply.body).unwrap_or(Value::Null);
        if (200..300).contains(&reply.status) {
            Ok(said)
        } else {
            Err(format!("{path}: {} {said}", reply.status))
        }
    }

    pub fn try_get(&self, path: &str) -> Option<Value> {
        self.call(Method::Get, path, None).ok()
    }

    pub fn get(&self, path: &str) -> Value {
        self.call(Method::Get, path, None).unwrap()
    }

    pub fn post(&self, path: &str, body: Option<&Value>) -> Value {
        self.call(Method::Post, path, body).unwrap()
    }

    /// Files a change and gives its id.
    pub fn file(&self, title: &str) -> String {
        self.try_file(title).unwrap()
    }

    pub fn try_file(&self, title: &str) -> Result<String, String> {
        let body = json!({
            "project": PROJECT,
            "title": title,
            "body": "Add a small note.",
            "effort": "small",
            "criteria": [{"kind": "command", "run": "sh check.sh", "says": "The checks pass."}],
        });
        let made = self.call(Method::Post, "/api/v1/tickets", Some(&body))?;
        Ok(made["id"].as_str().unwrap().to_string())
    }

    pub fn ticket(&self, id: &str) -> Value {
        self.get(&format!("/api/v1/tickets/{id}"))
    }

    pub fn published(&self, id: &str, most: Duration) -> Value {
        wait_until(&format!("{id} to be published"), most, || {
            let shown = self.try_get(&format!("/api/v1/tickets/{id}"))?;
            (shown["stage"] == "published").then_some(shown)
        })
    }

    /// The running step containers of this installation, of one ticket when named.
    pub fn steps(&self, ticket: Option<&str>) -> Vec<String> {
        // A worker of its own puts its name after the installation's.
        let name = if self.remote {
            format!("{}-remote", self.name)
        } else {
            self.name.clone()
        };
        let instance = format!("label={PRODUCT}.instance={name}");
        let mut args = vec!["ps", "-q", "--no-trunc", "--filter", &instance];
        let of = ticket.map(|t| format!("label={PRODUCT}.ticket={t}"));
        if let Some(of) = &of {
            args.extend(["--filter", of]);
        }
        docker(&args).lines().map(str::to_string).collect()
    }

    pub fn try_exec(&self, command: &[&str]) -> Option<String> {
        let args = [&["exec", &self.name][..], command].concat();
        run("docker", &args, "").ok()
    }

    pub fn exec(&self, command: &[&str]) -> String {
        let args = [&["exec", &self.name][..], command].concat();
        docker(&args)
    }

    /// git in the project's saved code, as the kernel keeps it.
    pub fn repo_git(&self, args: &[&str]) -> String {
        let repo = format!("/data/repos/{PROJECT}.git");
        let start = ["git", "-c", "safe.directory=*", "--git-dir", &repo];
        self.exec(&[&start[..], args].concat())
    }

    /// The saved code's main line holds its start and one merge for each of these changes,
    /// each holding the agent's one commit: nothing was merged twice.
    pub fn merged_once(&self, commits: &[String]) {
        let line = self.repo_git(&["rev-list", "--count", "--first-parent", "main"]);
        let log = self.repo_git(&["log", "--format=%s", "main"]);
        assert_eq!(line.trim(), (commits.len() + 1).to_string(), "{log}");
        for message in commits {
            assert_eq!(log.lines().filter(|l| l == message).count(), 1, "{log}");
        }
    }

    /// A practice script, read by the worker at its next step.
    pub fn script(&self, name: &str, rule: &Value) {
        let write = format!("cat > /data/scripts/{name}.json");
        let at = if self.remote {
            self.worker()
        } else {
            self.name.clone()
        };
        run(
            "docker",
            &["exec", "-i", &at, "sh", "-c", &write],
            &rule.to_string(),
        )
        .unwrap();
    }

    /// Ends the kernel in the ordinary way and reads what it recorded.
    pub fn stop_and_read(&mut self) -> Records {
        if self.remote {
            docker(&["rm", "-f", &self.worker()]);
        }
        // The command may be cut off by the very end it asks for.
        let _ = self.try_exec(&[PRODUCT, "stop", "--data-root", "/data"]);
        wait_until("the kernel to end", Duration::from_secs(90), || {
            let state = ["inspect", "--format", "{{.State.Running}}", &self.name];
            (docker(&state).trim() == "false").then_some(())
        });
        let code = docker(&["wait", &self.name]);
        assert_eq!(code.trim(), "0", "the kernel did not stop cleanly");
        let scratch = scratch(&format!("{}-records", self.name));
        let from = format!("{}:/data/db", self.name);
        docker(&["cp", &from, &scratch.join("db").display().to_string()]);
        let options = StoreOptions {
            durability: Durability::Off,
            ..StoreOptions::default()
        };
        let store = Store::open(&scratch, options).unwrap();
        let state = store.load().unwrap();
        let mut events = Vec::new();
        let mut after = None;
        loop {
            let page = store.events(&EventQuery::default(), after, 500).unwrap();
            after = page.items.last().map(|e| e.seq).or(after);
            let more = page.next.is_some() && !page.items.is_empty();
            events.extend(
                page.items
                    .into_iter()
                    .map(|e| (e.event.kind.clone(), e.event.stream.clone())),
            );
            if !more {
                break;
            }
        }
        drop(store);
        let _ = std::fs::remove_dir_all(scratch);
        Records { state, events }
    }
}

impl Drop for World {
    fn drop(&mut self) {
        if std::thread::panicking() {
            for name in [self.name.clone(), self.worker()] {
                let args = ["logs", "--tail", "60", &name];
                if let Ok(out) = Command::new("docker").args(args).output() {
                    println!(
                        "--- last lines of {name} ---\n{}{}",
                        String::from_utf8_lossy(&out.stdout),
                        String::from_utf8_lossy(&out.stderr)
                    );
                }
            }
        }
        let _ = run("docker", &["rm", "-f", "-v", &self.worker()], "");
        let _ = run("docker", &["rm", "-f", "-v", &self.name], "");
        // The workers are gone, so nothing makes another step container now.
        for name in [self.name.clone(), format!("{}-remote", self.name)] {
            let instance = format!("label={PRODUCT}.instance={name}");
            if let Ok(left) = run("docker", &["ps", "-aq", "--filter", &instance], "") {
                for id in left.lines() {
                    let _ = run("docker", &["rm", "-f", "-v", id], "");
                }
            }
        }
        for volume in [&self.volume, &self.worker_volume()] {
            let _ = run("docker", &["volume", "rm", "-f", volume], "");
        }
    }
}

pub struct Records {
    pub state: domain::state::State,
    events: Vec<(String, String)>,
}

impl Records {
    pub fn outcomes(&self, ticket: &str) -> Vec<Outcome> {
        self.state
            .attempts()
            .values()
            .filter(|a| a.ticket.as_ref().is_some_and(|t| t.to_string() == ticket))
            .filter_map(|a| a.outcome().cloned())
            .collect()
    }

    pub fn work_failures(&self, ticket: &str) -> u32 {
        self.state
            .tickets()
            .values()
            .find(|t| t.id.to_string() == ticket)
            .unwrap()
            .work_failures()
    }

    pub fn merges(&self, ticket: &str) -> usize {
        let stream = format!("ticket/{ticket}");
        self.events
            .iter()
            .filter(|(kind, on)| kind == "merge.merged" && *on == stream)
            .count()
    }

    /// Every invariant holds, nothing is left open, each of these was merged once and no
    /// effect was applied twice.
    pub fn sound(&self, merged: &[&str]) {
        let broken = domain::invariants::check(&self.state);
        assert!(broken.is_empty(), "{broken:?}");
        for ticket in merged {
            assert_eq!(self.merges(ticket), 1, "{ticket}");
        }
        let mut applied: BTreeMap<&str, usize> = BTreeMap::new();
        for (kind, on) in &self.events {
            if kind == "effect.applied" {
                *applied.entry(on).or_default() += 1;
            }
        }
        assert!(!applied.is_empty());
        applied.retain(|_, times| *times > 1);
        assert!(applied.is_empty(), "applied twice: {applied:?}");
        let incidents: Vec<&(String, String)> = self
            .events
            .iter()
            .filter(|(kind, _)| kind.starts_with("incident."))
            .collect();
        assert!(incidents.is_empty(), "{incidents:?}");
    }
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn copy_folder(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap().flatten() {
        let next = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy_folder(&entry.path(), &next);
        } else {
            std::fs::copy(entry.path(), next).unwrap();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::suite_from;

    /// What the stage tells the tests, with one of them changed.
    fn told(name: &str, value: Option<&str>) -> Option<super::Suite> {
        suite_from(|asked| {
            if asked == name {
                value.map(str::to_string)
            } else {
                (asked != "CHAOS_MINUTES").then(|| "x".to_string())
            }
        })
    }

    #[test]
    fn nothing_is_run_without_the_stage_and_everything_is_needed_within_it() {
        assert!(suite_from(|_| None).is_none());
        assert!(told("CHAOS_MINUTES", None).is_some());
        for lost in ["KERNEL_IMAGE", "STEP_IMAGE", "NETWORK", "SAMPLE"] {
            for value in [None, Some("")] {
                let got = std::panic::catch_unwind(|| told(lost, value).is_some());
                assert!(got.is_err(), "{lost} {value:?} passed quietly");
            }
        }
    }

    #[test]
    fn minutes_that_are_not_a_number_do_not_turn_into_an_ordinary_run() {
        let got = std::panic::catch_unwind(|| told("CHAOS_MINUTES", Some("5m")).is_some());
        assert!(got.is_err());
    }
}
