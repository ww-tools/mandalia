use std::io::Write;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};
use wire::{Client, ClientLimits, Outgoing, Target};

pub const MANIFEST: &str = r#"
schema = 1
key = "APP"
default_branch = "main"

[env]
image = "node:26-bookworm"

[[gate]]
id = "types"
stage = "fast"
run = "true"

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

/// What one run of the program gave.
pub struct Ran {
    pub code: i32,
    pub out: String,
    pub err: String,
}

impl Ran {
    pub fn ok(self) -> String {
        assert_eq!(self.code, 0, "{}\n{}", self.out, self.err);
        self.out
    }
}

pub struct Kit {
    pub dir: PathBuf,
    pub data: PathBuf,
    pub port: u16,
    served: Option<Child>,
}

static COUNTER: AtomicUsize = AtomicUsize::new(0);

/// A port for a server that is started later, perhaps more than once. It lies below the ports
/// the system hands out by itself, so no other listener or call takes it in between, and each
/// test process starts in a block of its own.
pub fn free_port() -> u16 {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let base = 10_000 + (std::process::id() as usize % 200) * 100;
    loop {
        let n = NEXT.fetch_add(1, Ordering::SeqCst);
        let port = u16::try_from(base + n % 100).unwrap();
        if TcpListener::bind(("127.0.0.1", port)).is_ok() {
            return port;
        }
    }
}

impl Kit {
    /// A folder with a home, a project folder and an empty place for the data.
    pub fn empty() -> Kit {
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!("cli-test-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("home/demo/.mandalia")).unwrap();
        std::fs::write(dir.join("home/demo/.mandalia/project.toml"), MANIFEST).unwrap();
        // A project is added with its history, so the folder has one.
        for args in [
            &["init", "-q", "--initial-branch=main"][..],
            &["add", "-A"],
            &[
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@localhost",
                "commit",
                "-qm",
                "start",
            ],
        ] {
            let done = std::process::Command::new("git")
                .arg("-C")
                .arg(dir.join("home/demo"))
                .args(args)
                .status()
                .unwrap();
            assert!(done.success());
        }
        Kit {
            data: dir.join("data"),
            port: free_port(),
            dir,
            served: None,
        }
    }

    /// A data folder set up with every default answer.
    pub fn set_up() -> Kit {
        let kit = Kit::empty();
        kit.run(&["setup", "--defaults"]).ok();
        kit
    }

    /// Set up and serving.
    pub fn serving() -> Kit {
        let mut kit = Kit::set_up();
        kit.serve(&[]);
        kit
    }

    /// The program with this folder's home. The port comes from the environment, so that
    /// tests side by side do not meet on one.
    pub fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_mandalia"));
        command
            .args(args)
            .arg("--data-root")
            .arg(&self.data)
            .env("HOME", self.dir.join("home"))
            .env("MANDALIA_INSTANCE__PORT", self.port.to_string())
            .current_dir(&self.dir);
        command
    }

    pub fn run(&self, args: &[&str]) -> Ran {
        self.run_with(args, "")
    }

    pub fn run_with(&self, args: &[&str], input: &str) -> Ran {
        finish(&mut self.command(args), input)
    }

    pub fn log(&self) -> String {
        std::fs::read_to_string(self.dir.join("serve.log")).unwrap_or_default()
    }

    /// Starts `serve` and leaves it running.
    pub fn spawn(&mut self, mut command: Command) {
        let log = std::fs::File::create(self.dir.join("serve.log")).unwrap();
        command
            .stdin(Stdio::piped())
            .stdout(log.try_clone().unwrap())
            .stderr(log);
        self.served = Some(command.spawn().unwrap());
    }

    pub fn serve(&mut self, more: &[&str]) {
        let args: Vec<&str> = [&["serve"], more].concat();
        let command = self.command(&args);
        self.spawn(command);
        self.wait_ready();
    }

    pub fn wait_ready(&mut self) {
        let until = Instant::now() + Duration::from_secs(30);
        while !self.log().contains("serve ready") {
            let ended = self.served.as_mut().unwrap().try_wait().unwrap();
            assert!(
                ended.is_none() && Instant::now() < until,
                "not ready: {}",
                self.log()
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Waits for `serve` to end by itself and gives its exit code.
    pub fn wait_end(&mut self) -> i32 {
        let mut child = self.served.take().unwrap();
        let until = Instant::now() + Duration::from_secs(30);
        loop {
            if let Some(status) = child.try_wait().unwrap() {
                return status.code().unwrap_or(-1);
            }
            if Instant::now() >= until {
                let _ = child.kill();
                panic!("serve did not end: {}", self.log());
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    pub fn say(&mut self, line: &str) {
        let stdin = self.served.as_mut().unwrap().stdin.as_mut().unwrap();
        writeln!(stdin, "{line}").unwrap();
    }

    pub fn close_stdin(&mut self) {
        drop(self.served.as_mut().unwrap().stdin.take());
    }

    /// The process id of `serve`.
    #[cfg(unix)]
    pub fn pid(&self) -> u32 {
        self.served.as_ref().unwrap().id()
    }

    pub fn running(&mut self) -> bool {
        self.served
            .as_mut()
            .is_some_and(|c| c.try_wait().unwrap().is_none())
    }

    pub fn token(&self) -> String {
        std::fs::read_to_string(self.data.join("secrets/admin-token")).unwrap()
    }

    /// One request straight to the interface.
    pub fn request(&self, port: u16, mut request: Outgoing, token: Option<&str>) -> (u16, Vec<u8>) {
        if let Some(token) = token {
            request
                .headers
                .add("authorization", format!("Bearer {token}"));
        }
        let client = Client::new(ClientLimits::default()).unwrap();
        let reply = client
            .send(&Target::http("127.0.0.1", port), request)
            .unwrap();
        (reply.status, reply.body)
    }

    pub fn demo(&self) -> String {
        self.dir.join("home/demo").display().to_string()
    }
}

pub fn finish(command: &mut Command, input: &str) -> Ran {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // A command that reads nothing may be gone before this is written.
    let _ = child.stdin.take().unwrap().write_all(input.as_bytes());
    let output = child.wait_with_output().unwrap();
    Ran {
        code: output.status.code().unwrap_or(-1),
        out: String::from_utf8_lossy(&output.stdout).into_owned(),
        err: String::from_utf8_lossy(&output.stderr).into_owned(),
    }
}

/// Compares with the kept file; `MANDALIA_UPDATE_GOLDEN=1` writes it.
pub fn golden(name: &str, got: &str) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("golden")
        .join(name);
    if std::env::var("MANDALIA_UPDATE_GOLDEN").is_ok() {
        std::fs::write(&path, got).unwrap();
    }
    let kept = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    assert_eq!(
        got, kept,
        "{name} differs; if it should, run once with MANDALIA_UPDATE_GOLDEN=1"
    );
}

impl Drop for Kit {
    fn drop(&mut self) {
        if let Some(mut child) = self.served.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}
