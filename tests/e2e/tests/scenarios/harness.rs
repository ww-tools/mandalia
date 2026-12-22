//! One installation in containers: its volume, its kernel, sometimes a worker of its own with
//! a volume of its own, and the calls a script would make. Everything it makes is removed
//! again.

use crate::program;
use domain::model::attempt::Outcome;
use domain::names::{ENV_PREFIX, MANIFEST_DIR, PRODUCT};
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
/// Every container the tests start has this: a crash inside one then leaves no core dump
/// of gigabytes on the person's disk.
const NO_CORE: &str = "--ulimit=core=1";

/// What `build/e2e.sh` tells the tests.
#[derive(Clone)]
pub struct Suite {
    pub kernel_image: String,
    pub step_image: String,
    pub network: String,
    /// The start of the name of everything this run makes.
    pub run: String,
    pub sample: PathBuf,
    /// The interface's folder, and the image with the browsers that drive it.
    pub web: PathBuf,
    pub page_image: String,
    /// The file that stands in for the agent program, and its checksum.
    pub stand_in: PathBuf,
    pub stand_in_sha256: String,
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
        web: PathBuf::from(needed("WEB")),
        page_image: needed("PAGE_IMAGE"),
        stand_in: PathBuf::from(needed("STAND_IN")),
        stand_in_sha256: needed("STAND_IN_SHA256"),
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
    /// The project says nothing about how it is checked.
    pub no_checks: bool,
    /// AI accounts run by the stand-in: their settings and keys.
    pub claude: Option<Claude>,
}

/// Accounts of the Claude Code adapter, with the stand-in installed as its program.
pub struct Claude {
    /// The whole settings file.
    pub settings: String,
    /// Each account that has a key, with the key.
    pub keys: Vec<(&'static str, &'static str)>,
}

impl Options {
    pub fn remote() -> Options {
        Options {
            remote: true,
            ..Options::default()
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
        world.install(options.no_checks, options.claude.as_ref());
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
        let mut args = vec!["run", "-d", "--init", NO_CORE, "--name", name];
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
                NO_CORE,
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

    /// Puts the settings, the keys and the installed program into the volume, before the
    /// kernel starts.
    fn prepare_claude(&self, claude: &Claude) {
        let scratch = scratch(&format!("{}-claude", self.name));
        std::fs::write(scratch.join("config.toml"), &claude.settings).unwrap();
        std::fs::create_dir_all(scratch.join("secrets")).unwrap();
        for (account, key) in &claude.keys {
            let file = scratch.join(format!("secrets/runtime.{account}.api_key"));
            std::fs::write(&file, key).unwrap();
            run("chmod", &["600", &file.display().to_string()], "").unwrap();
        }
        let body = std::fs::read(&self.suite.stand_in).unwrap();
        let (address, _) = program::server(body);
        let sha = &self.suite.stand_in_sha256;
        let row = program::row(&self.suite.stand_in, sha, &address);
        let cancel = std::sync::atomic::AtomicBool::new(false);
        adapters::program::install(&scratch, &row, Some(&address), &mut |_| {}, &cancel).unwrap();
        let name = format!("{}-prepare-claude", self.name);
        let data = format!("{}:/data", self.volume);
        let image = &self.suite.kernel_image;
        docker(&[
            "create",
            "--name",
            &name,
            "--network",
            "none",
            "-v",
            &data,
            image,
        ]);
        let from = format!("{}/.", scratch.display());
        docker(&["cp", &from, &format!("{name}:/data")]);
        docker(&["rm", &name]);
        let _ = std::fs::remove_dir_all(scratch);
    }

    fn install(&mut self, no_checks: bool, claude: Option<&Claude>) {
        docker(&["volume", "create", &self.volume]);
        let data = format!("{}:/data", self.volume);
        let setup = format!("{}-setup", self.name);
        docker(&[
            "run",
            "--rm",
            NO_CORE,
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
        if let Some(claude) = claude {
            self.prepare_claude(claude);
        }
        self.detached(&self.name, &self.volume, &[]);
        self.ready();
        self.exec(&["mkdir", "-p", "/projects", "/data/scripts"]);
        let scratch = scratch(&self.name);
        let folder = scratch.join(PROJECT);
        copy_folder(&self.suite.sample, &folder);
        if no_checks {
            std::fs::remove_dir_all(folder.join(MANIFEST_DIR)).unwrap();
        }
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

    /// Runs the interface's tests of this config in a browser container of the tests'
    /// network, signed in by a fresh single-use address.
    pub fn drive_page(&self, config: &str) {
        let page = Removed(format!("{}-page", self.name));
        let enter = self.post("/api/v1/session/grant", None);
        let kernel = format!("KERNEL={}", self.address());
        let enter = format!("ENTER={}", enter["url"].as_str().unwrap());
        let config = format!("browser/{config}");
        let modules = "mandalia-web-node-modules:/src/web/node_modules:ro";
        docker(&[
            "create",
            "--pull",
            "never",
            "--init",
            "--name",
            &page.0,
            "--network",
            &self.suite.network,
            "-v",
            modules,
            "-w",
            "/src/web",
            "-e",
            "CI=1",
            "-e",
            &kernel,
            "-e",
            &enter,
            &self.suite.page_image,
            "npx",
            "playwright",
            "test",
            "-c",
            &config,
        ]);
        for part in ["package.json", "tsconfig.json", "browser"] {
            let from = self.suite.web.join(part).display().to_string();
            docker(&["cp", &from, &format!("{}:/src/web/{part}", page.0)]);
        }
        let out = Command::new("docker")
            .args(["start", "-a", &page.0])
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&out.stdout);
        println!("{said}{}", String::from_utf8_lossy(&out.stderr));
        if !out.status.success() {
            let scratch = scratch(&page.0);
            let at = scratch.join("results").display().to_string();
            docker(&["cp", &format!("{}:/src/web/browser/results", page.0), &at]);
            print_files(&scratch);
            let _ = std::fs::remove_dir_all(scratch);
        }
        assert!(out.status.success(), "the page tests failed");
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

    /// The address its own page is served at, for a container of the tests' network.
    pub fn address(&self) -> String {
        format!("{}:{PORT}", self.name)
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

    /// Files a change of an effort, with a text and one command beside the project's check.
    pub fn file_as(&self, title: &str, body: &str, effort: &str, also: &str) -> String {
        let body = json!({
            "project": PROJECT,
            "title": title,
            "body": body,
            "effort": effort,
            "criteria": [
                {"kind": "command", "run": "sh check.sh", "says": "The checks pass."},
                {"kind": "command", "run": also, "says": "This passes too."},
            ],
        });
        let made = self.post("/api/v1/tickets", Some(&body));
        made["id"].as_str().unwrap().to_string()
    }

    /// The containers and networks an installation, or a part of it, has now.
    pub fn left(&self, part: &str) -> (Vec<String>, Vec<String>) {
        let label = format!("label={PRODUCT}.instance={}{part}", self.name);
        let lines = |args: &[&str]| docker(args).lines().map(str::to_string).collect();
        (
            lines(&["ps", "-aq", "--no-trunc", "--filter", &label]),
            lines(&["network", "ls", "-q", "--filter", &label]),
        )
    }

    /// The record of the last attempt at a change by that kind of agent; `None` for the last
    /// one that was no agent's.
    pub fn record_of(&self, id: &str, role: Option<&str>) -> String {
        let shown = self.ticket(id);
        let attempts = shown["attempts"].as_array().unwrap();
        let found = attempts
            .iter()
            .rfind(|a| a["role"].as_str() == role)
            .unwrap_or_else(|| panic!("no attempt of {role:?}: {shown}"));
        let a = found["id"].as_str().unwrap();
        let log = self.get(&format!("/api/v1/attempts/{a}/log"));
        log["text"].as_str().unwrap_or_default().to_string()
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
        let log = self.one_merge_each(commits.len());
        for message in commits {
            assert_eq!(log.lines().filter(|l| l == message).count(), 1, "{log}");
        }
    }

    /// The same when a step that could have committed was cut off. The step given out again
    /// goes on from that commit (spec 04 section 3), and the practice agent, which commits
    /// also when it finds its work done, then adds an empty one of the same name. So each
    /// message is on one commit that changes something, and on at most one more.
    pub fn merged_once_after_a_loss(&self, commits: &[String]) {
        let log = self.one_merge_each(commits.len());
        let changing = self.repo_git(&[
            "log",
            "--format=%s",
            "--diff-filter=ADMR",
            "--diff-merges=first-parent",
            "--no-patch",
            "main",
        ]);
        for message in commits {
            let done = changing.lines().filter(|l| l == message).count();
            assert_eq!(done, 1, "{log}");
            let all = log.lines().filter(|l| l == message).count();
            assert!(all <= 2, "{log}");
        }
    }

    /// Main holds its start and this many merges. Returns every subject in its history.
    fn one_merge_each(&self, changes: usize) -> String {
        let line = self.repo_git(&["rev-list", "--count", "--first-parent", "main"]);
        let log = self.repo_git(&["log", "--format=%s", "main"]);
        assert_eq!(line.trim(), (changes + 1).to_string(), "{log}");
        log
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

/// A container that is removed when the test is done with it, however it ends.
struct Removed(String);

impl Drop for Removed {
    fn drop(&mut self) {
        let _ = run("docker", &["rm", "-f", "-v", &self.0], "");
    }
}

impl Drop for World {
    fn drop(&mut self) {
        if std::thread::panicking() {
            for n in 1..=4 {
                let Some(shown) = self.try_get(&format!("/api/v1/tickets/HI-{n}")) else {
                    continue;
                };
                println!("--- HI-{n} of {} ---\n{shown}", self.name);
                let attempts = shown["attempts"].as_array().cloned().unwrap_or_default();
                for id in attempts.iter().filter_map(|a| a["id"].as_str()) {
                    let log = self.try_get(&format!("/api/v1/attempts/{id}/log"));
                    println!(
                        "--- {id} ---\n{}",
                        log.map(|l| l["text"].to_string()).unwrap_or_default()
                    );
                }
            }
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

    pub fn incidents(&self) -> usize {
        self.events
            .iter()
            .filter(|(kind, _)| kind == "incident.opened")
            .count()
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

/// Prints the text files below a folder.
fn print_files(folder: &Path) {
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        if entry.path().is_dir() {
            print_files(&entry.path());
        } else if let Ok(text) = std::fs::read_to_string(entry.path()) {
            println!("--- {} ---\n{text}", entry.path().display());
        }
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
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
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
        let all = [
            "KERNEL_IMAGE",
            "STEP_IMAGE",
            "NETWORK",
            "SAMPLE",
            "WEB",
            "PAGE_IMAGE",
            "STAND_IN",
            "STAND_IN_SHA256",
        ];
        for lost in all {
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
