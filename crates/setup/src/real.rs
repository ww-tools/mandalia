//! The real machine: the file system, the registry, the container engine's
//! command line, elevation and the network. A test root (`sandbox`) keeps every
//! change inside one folder and refuses to install anything on the machine.

use crate::checks::Network;
use crate::deps::{EngineRow, Facts};
use crate::host::{
    BINARY_NAME, COMPANIONS, DirItem, Identity, Lock, Machine, PathKind, Stat, SysInfo, System,
    cli_beside,
};
use crate::model::Log;
use std::fs;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

#[derive(Debug)]
pub struct RealMachine {
    sandbox: bool,
    /// Where the PATH is kept when the system has no registry value for it.
    path_file: Option<PathBuf>,
    /// Where a test root keeps the resume entry.
    resume_file: Option<PathBuf>,
    counter: AtomicU64,
}

/// A test root, made and given its plain name.
pub(crate) fn prepare_root(root: &Path) -> Result<PathBuf, String> {
    fs::create_dir_all(root).map_err(|e| format!("{}: {e}", root.display()))?;
    let root = fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    // Windows gives canonical paths a `\\?\` prefix that other programs dislike.
    Ok(
        match root.to_str().and_then(|text| text.strip_prefix(r"\\?\")) {
            Some(rest) if !rest.starts_with("UNC") => PathBuf::from(rest),
            Some(_) | None => root,
        },
    )
}

fn env_path(name: &str) -> Option<PathBuf> {
    std::env::var_os(name).map(PathBuf::from)
}

impl RealMachine {
    pub fn system() -> Result<RealMachine, String> {
        let machine = RealMachine {
            sandbox: false,
            path_file: None,
            resume_file: None,
            counter: AtomicU64::new(0),
        };
        let who = machine.try_identity()?;
        let path_file = (!cfg!(windows)).then(|| {
            crate::host::Layout::of(System::current(), &who)
                .data
                .join("path-entries.txt")
        });
        Ok(RealMachine {
            path_file,
            ..machine
        })
    }

    pub fn sandbox(root: &Path) -> RealMachine {
        RealMachine {
            sandbox: true,
            path_file: Some(root.join("path-entries.txt")),
            resume_file: Some(root.join("data").join("setup").join("resume-at-login.txt")),
            counter: AtomicU64::new(0),
        }
    }

    fn try_identity(&self) -> Result<Identity, String> {
        let (home_var, home_name) = if cfg!(windows) {
            ("USERPROFILE", "USERPROFILE")
        } else {
            ("HOME", "HOME")
        };
        let home = env_path(home_var).ok_or(format!(
            "{home_name} is not set, so setup cannot find your user folder"
        ))?;
        let local_data = if cfg!(windows) {
            env_path("LOCALAPPDATA")
                .ok_or("LOCALAPPDATA is not set, so setup cannot find your programs folder")?
        } else {
            home.clone()
        };
        Ok(Identity {
            user: std::env::var("USERNAME")
                .or_else(|_| std::env::var("USER"))
                .unwrap_or_else(|_| "unknown".to_string()),
            home,
            local_data,
            locale: std::env::var("LC_ALL")
                .or_else(|_| std::env::var("LANG"))
                .unwrap_or_default(),
            time_zone: std::env::var("TZ").unwrap_or_default(),
        })
    }

    fn refuse_on_a_test_root(&self, what: &str) -> Result<(), String> {
        if self.sandbox {
            Err(format!(
                "This is a test root, so setup does not {what} on the machine."
            ))
        } else {
            Ok(())
        }
    }
}

fn read_lines(file: &Path) -> io::Result<String> {
    match fs::read_to_string(file) {
        Ok(text) => Ok(text.trim().to_string()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(e),
    }
}

#[cfg(windows)]
fn hidden(entry: &fs::DirEntry) -> bool {
    use std::os::windows::fs::MetadataExt;
    const HIDDEN_OR_SYSTEM: u32 = 0x2 | 0x4;
    entry
        .metadata()
        .is_ok_and(|data| data.file_attributes() & HIDDEN_OR_SYSTEM != 0)
}

#[cfg(not(windows))]
fn hidden(_entry: &fs::DirEntry) -> bool {
    false
}

struct HeldLock {
    _file: fs::File,
}

impl Machine for RealMachine {
    fn system(&self) -> System {
        System::current()
    }

    fn identity(&self) -> Identity {
        self.try_identity().unwrap_or(Identity {
            user: "unknown".to_string(),
            home: PathBuf::from("."),
            local_data: PathBuf::from("."),
            locale: String::new(),
            time_zone: String::new(),
        })
    }

    fn now(&self) -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0)
    }

    fn unique(&self) -> String {
        let mut bytes = [0u8; 8];
        let random = getrandom::fill(&mut bytes).is_ok();
        let n = self.counter.fetch_add(1, Ordering::SeqCst);
        let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        format!(
            "{}-{n}-{}",
            std::process::id(),
            if random { hex } else { String::new() }
        )
    }

    fn sysinfo(&self, near: &Path) -> SysInfo {
        sysinfo(near)
    }

    fn path_dirs(&self) -> Vec<PathBuf> {
        std::env::var_os("PATH")
            .map(|value| std::env::split_paths(&value).collect())
            .unwrap_or_default()
    }

    fn port_free(&self, listen: &str) -> bool {
        listen
            .parse::<SocketAddr>()
            .ok()
            .is_some_and(|addr| TcpListener::bind(addr).is_ok())
    }

    fn next_free_port(&self, listen: &str) -> Option<u16> {
        let addr = listen.parse::<SocketAddr>().ok()?;
        (1..=50u16)
            .filter_map(|step| addr.port().checked_add(step))
            .find(|port| TcpListener::bind(SocketAddr::new(addr.ip(), *port)).is_ok())
    }

    fn reach(&self, url: &str) -> Network {
        // Any answer at all proves the network works.
        let date = match crate::fetch::get(url, &[]) {
            Ok(reply) => reply.headers.get("date").map(str::to_string),
            Err(reason) => return Network::Failed { reason },
        };
        let skew_seconds = date
            .and_then(|text| httpdate::parse_http_date(&text).ok())
            .map(|server| match SystemTime::now().duration_since(server) {
                Ok(ahead) => i64::try_from(ahead.as_secs()).unwrap_or(i64::MAX),
                Err(behind) => -i64::try_from(behind.duration().as_secs()).unwrap_or(i64::MAX),
            });
        Network::Reached { skew_seconds }
    }

    fn package_file(&self, name: &str) -> io::Result<Option<Vec<u8>>> {
        let running = std::env::current_exe()?;
        let path = if name == BINARY_NAME {
            cli_beside(&running)
        } else if COMPANIONS.contains(&name) {
            match running.parent() {
                Some(dir) => dir.join(name),
                None => return Ok(None),
            }
        } else {
            return Ok(None);
        };
        match fs::read(&path) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }

    fn running_program(&self) -> Option<PathBuf> {
        std::env::current_exe().ok()
    }

    fn temp_dir(&self) -> PathBuf {
        std::env::temp_dir().join("mandalia-setup")
    }

    fn data_root(&self, _instance: &str, default: &Path) -> PathBuf {
        default.to_path_buf()
    }

    fn stat(&self, path: &Path) -> Option<Stat> {
        fs::metadata(path).ok().map(|m| Stat { dir: m.is_dir() })
    }

    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        fs::read(path)
    }

    fn list(&self, dir: &Path) -> io::Result<Vec<DirItem>> {
        Ok(fs::read_dir(dir)?
            .flatten()
            .map(|entry| DirItem {
                name: entry.file_name().to_string_lossy().to_string(),
                dir: entry.path().is_dir(),
                hidden: hidden(&entry),
            })
            .collect())
    }

    fn lock(&self, path: &Path) -> Result<Lock, String> {
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir).map_err(|e| crate::host::not_locked(dir, &e))?;
        }
        let file = fs::OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(false)
            .open(path)
            .map_err(|e| crate::host::not_locked(path, &e))?;
        match file.try_lock() {
            Ok(()) => Ok(Box::new(HeldLock { _file: file })),
            Err(fs::TryLockError::WouldBlock) => Err(
                "Another setup is already running. Finish it or close it, then try again."
                    .to_string(),
            ),
            Err(fs::TryLockError::Error(e)) => Err(crate::host::not_locked(path, &e)),
        }
    }

    fn make_dir(&self, path: &Path) -> io::Result<()> {
        fs::create_dir(path)
    }

    fn write_new(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        fs::write(path, bytes)
    }

    fn sync_file(&self, path: &Path) -> io::Result<()> {
        fs::OpenOptions::new().write(true).open(path)?.sync_all()
    }

    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        fs::rename(from, to)
    }

    fn sync_dir(&self, dir: &Path) -> io::Result<()> {
        // Windows cannot open a folder to flush it; the rename is already durable there.
        if cfg!(windows) {
            return Ok(());
        }
        fs::File::open(dir)?.sync_all()
    }

    fn remove_file(&self, path: &Path) -> io::Result<()> {
        fs::remove_file(path)
    }

    fn remove_dir(&self, path: &Path) -> io::Result<()> {
        fs::remove_dir(path)
    }

    fn remove_tree(&self, path: &Path) -> io::Result<()> {
        fs::remove_dir_all(path)
    }

    fn restrict_to_owner(&self, path: &Path) -> io::Result<()> {
        restrict_to_owner(path)
    }

    fn remove_after_exit(&self, exe: &Path, folders: &[PathBuf]) -> io::Result<()> {
        delete_after_exit(exe, folders)
    }

    fn path_read(&self) -> io::Result<(String, PathKind)> {
        match &self.path_file {
            Some(file) => Ok((read_lines(file)?, PathKind::Plain)),
            None => user_path_read(),
        }
    }

    fn path_write(&self, value: &str, kind: PathKind) -> io::Result<()> {
        match &self.path_file {
            Some(file) if value.is_empty() => match fs::remove_file(file) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
                Ok(()) | Err(_) => Ok(()),
            },
            Some(file) => fs::write(file, value),
            None => user_path_write(value, kind),
        }
    }

    fn resume_set(&self, command: &str) -> io::Result<()> {
        match &self.resume_file {
            Some(file) => {
                if let Some(dir) = file.parent() {
                    fs::create_dir_all(dir)?;
                }
                fs::write(file, command)
            }
            None => run_once_set(crate::host::RESUME_NAME, command),
        }
    }

    fn resume_clear(&self) -> io::Result<()> {
        match &self.resume_file {
            Some(file) => match fs::remove_file(file) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
                Ok(()) | Err(_) => Ok(()),
            },
            None => run_once_clear(crate::host::RESUME_NAME),
        }
    }

    fn resume_waiting(&self) -> bool {
        match &self.resume_file {
            Some(file) => file.is_file(),
            None => run_once_waiting(crate::host::RESUME_NAME),
        }
    }

    fn engine_facts(&self, row: &EngineRow) -> Facts {
        let on_path = runs_ok(&[row.client.clone(), "--version".to_string()], 20);
        let client = if on_path {
            Some(row.client.clone())
        } else {
            first_existing(&row.client_paths)
        };
        let server_version = client.as_deref().and_then(server_version);
        let missing = client.is_none();
        Facts {
            server_version,
            app_path: first_existing(&row.app_paths),
            // Only asked when something has to be installed: both are slow.
            os_feature_ok: !missing || runs_ok(&row.os_feature_check, 30),
            package_manager_ok: missing
                && !row.package_check.is_empty()
                && runs_ok(&row.package_check, 30),
            client,
        }
    }

    fn engine_start(&self, row: &EngineRow, wait_seconds: u64, log: &Log) -> Result<(), String> {
        self.refuse_on_a_test_root("start a program")?;
        let app = first_existing(&row.app_paths).ok_or_else(|| {
            format!(
                "{} is installed but its program was not found. Start it yourself, then check again.",
                row.name
            )
        })?;
        start_program(&app).map_err(|e| format!("could not start {}: {e}", row.name))?;
        let client = first_existing(&row.client_paths).unwrap_or_else(|| row.client.clone());
        let deadline = Instant::now() + Duration::from_secs(wait_seconds);
        loop {
            if server_version(&client).is_some() {
                return Ok(());
            }
            if Instant::now() >= deadline {
                return Err(format!(
                    "{} was started but did not answer within {wait_seconds} seconds. It may be waiting for you in its own window.",
                    row.name
                ));
            }
            log.line(format!("Waiting for {} to answer", row.name));
            std::thread::sleep(Duration::from_secs(5));
        }
    }

    fn engine_prove(
        &self,
        row: &EngineRow,
        client: &str,
        image_id: &str,
        log: &Log,
    ) -> Result<(), String> {
        let remove_volume = strings(&["volume", "rm", "-f", &row.probe_volume]);
        // A probe volume left by a stopped run goes first.
        let _ = Cmd::new(client, &remove_volume).run();
        let args = prove_args(row, image_id);
        let result = Cmd::new(client, &args).timeout(600).log(log).run();
        let _ = Cmd::new(client, &remove_volume).run();
        match result {
            Ok(out) if out.ok() && out.stdout.contains(&row.probe_expect) => Ok(()),
            Ok(out) if out.timed_out => {
                Err("the test container did not finish in time".to_string())
            }
            Ok(out) => Err(format!("the test container failed: {}", out.last_words())),
            Err(e) => Err(format!("the test container could not be started: {e}")),
        }
    }

    fn package_install(&self, command: &[String], log: &Log) -> Result<i32, String> {
        self.refuse_on_a_test_root("install anything")?;
        let (program, args) = command
            .split_first()
            .ok_or("the package manager command is empty")?;
        let out = Cmd::new(program, args)
            .timeout(3600)
            .log(log)
            .run()
            .map_err(|e| e.to_string())?;
        Ok(out.code.unwrap_or(-1))
    }

    fn elevated(&self, program: &str, args: &[String], log: &Log) -> Result<i32, String> {
        self.refuse_on_a_test_root("run anything with administrator rights")?;
        run_elevated(program, args, log)
    }

    fn fetch(&self, url: &str, to: &Path, log: &Log) -> Result<(), String> {
        self.refuse_on_a_test_root("download anything")?;
        download(url, to, log)
    }

    fn verify_signer(&self, file: &Path, expected: &str) -> Result<String, String> {
        verify_signer(file, expected)
    }
}

// ---------------------------------------------------------------- engine commands

fn runs_ok(command: &[String], seconds: u64) -> bool {
    match command.split_first() {
        Some((program, args)) => Cmd::new(program, args)
            .timeout(seconds)
            .run()
            .map(|out| out.ok())
            .unwrap_or(false),
        None => true,
    }
}

fn first_existing(paths: &[String]) -> Option<String> {
    paths
        .iter()
        .map(|p| expand_env(p))
        .find(|p| Path::new(p).is_file())
}

fn server_version(client: &str) -> Option<String> {
    let args = strings(&["version", "--format", "{{.Server.Version}}"]);
    let out = Cmd::new(client, &args).timeout(30).run().ok()?;
    let version = out.stdout.trim().to_string();
    (out.ok() && !version.is_empty()).then_some(version)
}

/// Replaces `%NAME%` with that environment variable, where it is set.
pub(crate) fn expand_env(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('%') {
        out.push_str(before);
        match after.split_once('%') {
            Some((name, tail)) => {
                match std::env::var(name) {
                    Ok(value) => out.push_str(&value),
                    Err(_) => {
                        out.push('%');
                        out.push_str(name);
                        out.push('%');
                    }
                }
                rest = tail;
            }
            None => {
                out.push('%');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

#[cfg(any(windows, test))]
pub(crate) fn string_to_utf16le(text: &str) -> Vec<u8> {
    text.encode_utf16()
        .chain(std::iter::once(0))
        .flat_map(u16::to_le_bytes)
        .collect()
}

#[cfg(windows)]
fn user_path_read() -> io::Result<(String, PathKind)> {
    crate::windows::user_path_read()
}

#[cfg(windows)]
fn user_path_write(value: &str, kind: PathKind) -> io::Result<()> {
    crate::windows::user_path_write(value, kind)
}

#[cfg(windows)]
fn run_once_set(name: &str, command: &str) -> io::Result<()> {
    crate::windows::run_once_set(name, command)
}

#[cfg(windows)]
fn run_once_clear(name: &str) -> io::Result<()> {
    crate::windows::run_once_clear(name)
}

#[cfg(windows)]
fn run_once_waiting(name: &str) -> bool {
    crate::windows::run_once_waiting(name)
}

#[cfg(not(windows))]
fn not_here<T>() -> io::Result<T> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "this version changes user settings only on Windows",
    ))
}

#[cfg(not(windows))]
fn user_path_read() -> io::Result<(String, PathKind)> {
    not_here()
}

#[cfg(not(windows))]
fn user_path_write(_value: &str, _kind: PathKind) -> io::Result<()> {
    not_here()
}

#[cfg(not(windows))]
fn run_once_set(_name: &str, _command: &str) -> io::Result<()> {
    not_here()
}

#[cfg(not(windows))]
fn run_once_waiting(_name: &str) -> bool {
    false
}

#[cfg(not(windows))]
fn run_once_clear(_name: &str) -> io::Result<()> {
    not_here()
}

// ---------------------------------------------------------------- commands

#[derive(Clone, Debug, Default)]
pub(crate) struct CmdOutput {
    pub code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
    pub timed_out: bool,
}

impl CmdOutput {
    pub fn ok(&self) -> bool {
        self.code == Some(0)
    }

    /// The last thing the command said, for an error message.
    pub(crate) fn last_words(&self) -> String {
        let text = if self.stderr.trim().is_empty() {
            &self.stdout
        } else {
            &self.stderr
        };
        let line = text.lines().rev().find(|l| !l.trim().is_empty());
        line.unwrap_or("no output").trim().to_string()
    }
}

pub struct Cmd<'a> {
    program: &'a str,
    args: &'a [String],
    env: &'a [(&'a str, String)],
    timeout: Duration,
    log: Option<&'a Log>,
}

impl<'a> Cmd<'a> {
    fn new(program: &'a str, args: &'a [String]) -> Cmd<'a> {
        Cmd {
            program,
            args,
            env: &[],
            timeout: Duration::from_secs(30),
            log: None,
        }
    }

    fn timeout(mut self, seconds: u64) -> Cmd<'a> {
        self.timeout = Duration::from_secs(seconds);
        self
    }

    fn log(mut self, log: &'a Log) -> Cmd<'a> {
        self.log = Some(log);
        self
    }

    fn env(mut self, env: &'a [(&'a str, String)]) -> Cmd<'a> {
        self.env = env;
        self
    }

    fn run(&self) -> io::Result<CmdOutput> {
        let mut child = Command::new(self.program)
            .args(self.args)
            .envs(self.env.iter().map(|(k, v)| (*k, v.as_str())))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let out = spawn_reader(child.stdout.take(), self.log.cloned());
        let err = spawn_reader(child.stderr.take(), self.log.cloned());
        let deadline = Instant::now() + self.timeout;
        let mut timed_out = false;
        let status = loop {
            if let Some(status) = child.try_wait()? {
                break Some(status);
            }
            if Instant::now() >= deadline {
                timed_out = true;
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
            std::thread::sleep(Duration::from_millis(100));
        };
        Ok(CmdOutput {
            code: status.and_then(|s| s.code()),
            stdout: out.join().unwrap_or_default(),
            stderr: err.join().unwrap_or_default(),
            timed_out,
        })
    }
}

fn spawn_reader<R: Read + Send + 'static>(
    source: Option<R>,
    log: Option<Log>,
) -> JoinHandle<String> {
    std::thread::spawn(move || {
        let mut all = String::new();
        let Some(source) = source else {
            return all;
        };
        let mut reader = BufReader::new(source);
        let mut buffer = Vec::new();
        loop {
            buffer.clear();
            match reader.read_until(b'\n', &mut buffer) {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    let line = String::from_utf8_lossy(&buffer);
                    if let Some(log) = &log {
                        let shown = line.trim();
                        if !shown.is_empty() {
                            log.line(shown);
                        }
                    }
                    all.push_str(&line);
                }
            }
        }
        all
    })
}

fn strings(items: &[&str]) -> Vec<String> {
    crate::host::strings(items)
}

/// Runs a PowerShell script. Values go in through environment variables,
/// never by pasting them into the script text.
fn powershell(
    script: &str,
    env: &[(&str, String)],
    timeout: u64,
    log: Option<&Log>,
) -> io::Result<CmdOutput> {
    let args = strings(&["-NoProfile", "-NonInteractive", "-Command", script]);
    let mut cmd = Cmd::new("powershell.exe", &args).timeout(timeout).env(env);
    cmd.log = log;
    cmd.run()
}

fn quote_arg(arg: &str) -> String {
    if !arg.is_empty() && !arg.contains([' ', '\t', '"']) {
        arg.to_string()
    } else {
        format!("\"{}\"", arg.replace('"', "\\\""))
    }
}

/// Runs one program with administrator rights. Windows shows its own prompt.
/// Returns the program's exit code, or DECLINED if the person said no.
fn run_elevated(program: &str, args: &[String], log: &Log) -> Result<i32, String> {
    let joined: Vec<String> = args.iter().map(|a| quote_arg(a)).collect();
    let script = "$ErrorActionPreference = 'Stop'; \
        try { \
          if ($env:MANDALIA_SETUP_ARGS) { $p = Start-Process -FilePath $env:MANDALIA_SETUP_PROGRAM -ArgumentList $env:MANDALIA_SETUP_ARGS -Verb RunAs -Wait -PassThru } \
          else { $p = Start-Process -FilePath $env:MANDALIA_SETUP_PROGRAM -Verb RunAs -Wait -PassThru } \
        } catch { Write-Output $_.Exception.Message; exit 1223 }; \
        exit $p.ExitCode";
    let env = [
        ("MANDALIA_SETUP_PROGRAM", program.to_string()),
        ("MANDALIA_SETUP_ARGS", joined.join(" ")),
    ];
    let out = powershell(script, &env, 3600, Some(log)).map_err(|e| e.to_string())?;
    out.code
        .ok_or_else(|| "the elevated program gave no exit code".to_string())
}

/// Checks a downloaded file's publisher signature. Returns the signer's name.
fn verify_signer(file: &Path, expected: &str) -> Result<String, String> {
    if !cfg!(windows) {
        return Err(
            "publisher signatures can be checked on Windows only in this version".to_string(),
        );
    }
    let script = "$s = Get-AuthenticodeSignature -LiteralPath $env:MANDALIA_SETUP_FILE; \
        if ($s.Status -ne 'Valid') { Write-Output ('status ' + $s.Status); exit 3 }; \
        Write-Output $s.SignerCertificate.Subject";
    let env = [("MANDALIA_SETUP_FILE", file.to_string_lossy().to_string())];
    let out = powershell(script, &env, 120, None).map_err(|e| e.to_string())?;
    let subject = out.stdout.trim().to_string();
    if !out.ok() {
        return Err(format!("the file's signature is not valid ({subject})"));
    }
    if subject.contains(expected) {
        Ok(subject)
    } else {
        Err(format!(
            "the file is signed by \"{subject}\", not by \"{expected}\""
        ))
    }
}

/// The one container setup runs: the test of the engine. It runs an image that
/// is already on the machine, named by its id, and `--pull never` makes a
/// missing one an error instead of a download (spec 10 section 11.3, rule 5).
fn prove_args(row: &EngineRow, image_id: &str) -> Vec<String> {
    let mut args = strings(&[
        "run",
        "--rm",
        "--pull",
        "never",
        "-v",
        &format!("{}:/probe", row.probe_volume),
        image_id,
    ]);
    args.extend(row.probe_command.iter().cloned());
    args
}

fn download(url: &str, to: &Path, log: &Log) -> Result<(), String> {
    let mut reply =
        crate::fetch::open_following(url).map_err(|e| format!("download failed: {e}"))?;
    if !(200..300).contains(&reply.status) {
        return Err(format!(
            "download failed: the server answered with HTTP {}",
            reply.status
        ));
    }
    let total: Option<u64> = reply
        .headers
        .get("content-length")
        .and_then(|v| v.parse().ok());
    let mut file = fs::File::create(to).map_err(|e| e.to_string())?;
    let mut done: u64 = 0;
    let mut next_report: u64 = 0;
    while let Some(piece) = reply
        .next_chunk()
        .map_err(|e| format!("download failed: {}", crate::fetch::plain(&e)))?
    {
        file.write_all(&piece).map_err(|e| e.to_string())?;
        done += piece.len() as u64;
        if done >= next_report {
            next_report = done + 50_000_000;
            match total {
                Some(total) => log.line(format!(
                    "Downloaded {} of {} MB",
                    done / 1_000_000,
                    total / 1_000_000
                )),
                None => log.line(format!("Downloaded {} MB", done / 1_000_000)),
            }
        }
    }
    file.sync_all().map_err(|e| e.to_string())
}

/// Opens an address in the person's browser. Not a change to the machine.
pub fn open_in_browser(url: &str) -> io::Result<()> {
    let mut command = if cfg!(windows) {
        let mut c = Command::new("rundll32");
        c.args(["url.dll,FileProtocolHandler", url]);
        c
    } else if cfg!(target_os = "macos") {
        let mut c = Command::new("open");
        c.arg(url);
        c
    } else {
        let mut c = Command::new("xdg-open");
        c.arg(url);
        c
    };
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_| ())
}

fn start_program(path: &str) -> io::Result<()> {
    Command::new(path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_| ())
}

/// Deletes the running program and then its folders, once this process has
/// ended. Windows will not delete a program while it runs.
#[cfg(windows)]
fn delete_after_exit(exe: &Path, folders: &[PathBuf]) -> io::Result<()> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let mut script = format!("ping -n 3 127.0.0.1 >NUL & del /F /Q \"{}\"", exe.display());
    for folder in folders {
        script.push_str(&format!(" & rmdir \"{}\"", folder.display()));
    }
    // Inside quotes cmd still expands %NAME% and ends at a quote, so a path
    // holding either is left for the deployer rather than guessed at.
    if script.matches('"').count() != 2 * (folders.len() + 1) || script.contains('%') {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "the path has characters that cannot be passed on safely",
        ));
    }
    Command::new("cmd")
        .raw_arg(format!("/D /C \"{script}\""))
        .current_dir(std::env::temp_dir())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map(|_| ())
}

#[cfg(not(windows))]
fn delete_after_exit(exe: &Path, folders: &[PathBuf]) -> io::Result<()> {
    fs::remove_file(exe)?;
    for folder in folders {
        let _ = fs::remove_dir(folder);
    }
    Ok(())
}

// ---------------------------------------------------------------- permissions

#[cfg(unix)]
fn restrict_to_owner(path: &Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let mode = if path.is_dir() { 0o700 } else { 0o600 };
    fs::set_permissions(path, fs::Permissions::from_mode(mode))
}

#[cfg(windows)]
fn restrict_to_owner(path: &Path) -> io::Result<()> {
    let fail = |text: String| io::Error::new(io::ErrorKind::PermissionDenied, text);
    let who = Cmd::new("whoami", &strings(&["/user", "/fo", "csv", "/nh"])).run()?;
    let sid = who
        .stdout
        .trim()
        .rsplit(',')
        .next()
        .map(|s| s.trim_matches('"').to_string())
        .filter(|s| s.starts_with("S-1-"))
        .ok_or_else(|| fail("could not read the current user's id".to_string()))?;
    let grant = if path.is_dir() {
        format!("*{sid}:(OI)(CI)F")
    } else {
        format!("*{sid}:F")
    };
    let args = vec![
        path.to_string_lossy().to_string(),
        "/inheritance:r".to_string(),
        "/grant:r".to_string(),
        grant,
    ];
    let out = Cmd::new("icacls", &args).run()?;
    if out.ok() {
        Ok(())
    } else {
        Err(fail(out.last_words()))
    }
}

// ---------------------------------------------------------------- system facts

/// Measures the machine. `near` is a folder on the drive setup will write to.
fn sysinfo(near: &Path) -> SysInfo {
    let fallback = SysInfo {
        os: std::env::consts::OS.to_string(),
        ..SysInfo::default()
    };
    if !cfg!(windows) {
        return fallback;
    }
    let script = "$cs = Get-CimInstance Win32_ComputerSystem; \
        $os = Get-CimInstance Win32_OperatingSystem; \
        $cpu = Get-CimInstance Win32_Processor | Select-Object -First 1; \
        $drive = (Get-Item -LiteralPath $env:MANDALIA_SETUP_DIR).PSDrive; \
        [pscustomobject]@{ \
          os = [string]$os.Caption; \
          build = [int]$os.BuildNumber; \
          memory_mb = [int64][math]::Floor($cs.TotalPhysicalMemory / 1MB); \
          free_disk_mb = [int64][math]::Floor($drive.Free / 1MB); \
          hypervisor = [bool]$cs.HypervisorPresent; \
          firmware_virtualisation = [bool]$cpu.VirtualizationFirmwareEnabled \
        } | ConvertTo-Json -Compress";
    let nearest = near
        .ancestors()
        .find(|p| p.is_dir())
        .map_or_else(|| PathBuf::from("."), Path::to_path_buf);
    let env = [("MANDALIA_SETUP_DIR", nearest.to_string_lossy().to_string())];
    match powershell(script, &env, 60, None) {
        Ok(out) if out.ok() => serde_json::from_str(out.stdout.trim()).unwrap_or(fallback),
        Ok(_) | Err(_) => fallback,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_engine_test_runs_an_image_by_id_and_never_pulls_or_builds() {
        let tables = crate::steps::Tables::load().unwrap();
        for platform in ["windows", "macos", "linux"] {
            let row = tables.deps.row(platform).unwrap();
            let args = prove_args(row, "sha256:0123abcd");
            let at = |word: &str| args.iter().position(|a| a == word);
            assert_eq!(args.first().map(String::as_str), Some("run"), "{platform}");
            // `--pull never` comes before the image, so the engine reads it.
            let pull = at("--pull").unwrap();
            assert_eq!(args.get(pull + 1).map(String::as_str), Some("never"));
            assert!(pull < at("sha256:0123abcd").unwrap(), "{platform}");
            // No other subcommand that fetches or makes an image.
            for word in [
                "pull", "build", "create", "load", "buildx", "compose", "always",
            ] {
                assert!(at(word).is_none(), "{platform}: {word}");
            }
        }
    }

    #[test]
    fn registry_text_is_utf16_with_a_terminator() {
        assert_eq!(string_to_utf16le("a;b"), [97, 0, 59, 0, 98, 0, 0, 0]);
    }

    #[test]
    fn expand_env_leaves_unknown_names() {
        // A variable every process has; a test cannot set one without unsafe code.
        let path = std::env::var("PATH").unwrap();
        assert_eq!(expand_env("a%PATH%b"), format!("a{path}b"));
        assert_eq!(
            expand_env("%MANDALIA_SETUP_NOT_SET%\\x"),
            "%MANDALIA_SETUP_NOT_SET%\\x"
        );
        assert_eq!(expand_env("100%"), "100%");
    }

    #[test]
    fn a_second_lock_on_the_same_file_is_refused() {
        let dir = std::env::temp_dir().join(format!("mandalia-lock-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let machine = RealMachine::sandbox(&dir);
        let path = dir.join("setup.lock");
        let first = machine.lock(&path).unwrap();
        let second = machine.lock(&path).err().unwrap();
        assert!(second.contains("already running"), "{second}");
        drop(first);
        assert!(machine.lock(&path).is_ok());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
