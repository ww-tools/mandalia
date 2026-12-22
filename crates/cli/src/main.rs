//! The `mandalia` program. In this version it is the installer and its companions:
//! `setup`, `doctor`, `uninstall` and `secret list`.
//!
//! Started with no arguments under the name `mandalia-setup-…`, which is what a
//! double-click on the download does, it opens the setup wizard.

use setup::host::Host;
use setup::manifest::{Entry, Manifest};
use setup::model::{Answers, Log, State, StepId, VERSION, Verdict};
use setup::secrets::SecretStore;
use setup::steps::{self, Ctx, Tables};
use setup::{doctor, uninstall, wizard};
use std::io::Write;
use std::process::ExitCode;

const HELP: &str = "\
mandalia: the command line. People use the mandalia window; this is for scripts.

Usage:
  mandalia setup                  open setup in the mandalia window
  mandalia setup --defaults       set up with every default answer, no questions
  mandalia setup --answers FILE   set up unattended from an answers file
        --dry-run                 with either of the two above: show the plan, change nothing
        --no-browser              serve setup on a local address and print it, with no window
  mandalia doctor [--json] [--fix] check an existing install; --fix changes nothing you chose
  mandalia uninstall [--yes]      remove what setup installed; data is kept
        --delete-data NAME        also delete the instance called NAME
  mandalia secret list            list stored credentials, never their values
  mandalia agents [--json]        list the agent roles and what each may do
        --brief ROLE              print one role's brief as the agent receives it
  mandalia version

  --root DIR                      with any command: a test root. Everything is
                                  written inside DIR and nothing is installed
                                  on the machine.

Not in this version: the kernel (serve, runner, supervise), the terminal
wizard, and installing a container engine on Linux or macOS.";

/// Exit codes: 0 done, 1 a check failed, 2 the command was wrong or broke,
/// 3 a restart is needed before setup can continue.
const FAILED: u8 = 1;
const BROKE: u8 = 2;
const RESTART: u8 = 3;

struct Args {
    list: Vec<String>,
}

impl Args {
    /// Removes a flag and says whether it was there.
    fn flag(&mut self, name: &str) -> bool {
        let before = self.list.len();
        self.list.retain(|arg| arg != name);
        self.list.len() != before
    }

    /// Removes an option and its value.
    fn option(&mut self, name: &str) -> Result<Option<String>, String> {
        match self.list.iter().position(|arg| arg == name) {
            None => Ok(None),
            Some(index) if index + 1 < self.list.len() => {
                let value = self.list.remove(index + 1);
                self.list.remove(index);
                Ok(Some(value))
            }
            Some(_) => Err(format!("{name} needs a value")),
        }
    }

    fn done(&self) -> Result<(), String> {
        match self.list.first() {
            None => Ok(()),
            Some(extra) => Err(format!(
                "\"{extra}\" is not understood here. Try: mandalia help"
            )),
        }
    }
}

fn setup(mut args: Args, root: Option<String>) -> Result<u8, String> {
    let host = Host::for_root(root.clone())?;
    let answers_file = args.option("--answers")?;
    let defaults = args.flag("--defaults");
    let dry_run = args.flag("--dry-run");
    let resume = args.flag("--resume");
    let no_browser = args.flag("--no-browser");
    if args.flag("--terminal") {
        return Err("the terminal wizard is not in this version. Use the browser wizard, or --answers FILE.".to_string());
    }
    args.done()?;

    let tables = Tables::load()?;
    let saved = State::load(&host).map_err(|e| format!("saved progress cannot be read: {e}"))?;

    if answers_file.is_some() || defaults {
        let answers = match &answers_file {
            Some(file) => {
                let text = std::fs::read_to_string(file).map_err(|e| format!("{file}: {e}"))?;
                Answers::from_toml(&text, &tables.catalogue)?
            }
            None => Answers::default(),
        };
        // Where the answers put the application, unless it is installed already.
        let host = host.placed(&answers);
        if dry_run {
            println!("Setup would make these changes. Nothing has been changed.");
            for line in steps::plan_text(&host, &tables, &answers) {
                println!("  {line}");
            }
            return Ok(0);
        }
        let mut state = State::new(answers);
        if let Some(saved) = saved {
            state.folders_to_record = saved.folders_to_record;
            state.resume_pending = saved.resume_pending;
        }
        let log = Log::new(true);
        let result = steps::run_locked(&mut Ctx {
            host: &host,
            tables: &tables,
            state: &mut state,
            log: &log,
        })?;
        let changes = log.changes();
        if !changes.is_empty() {
            println!();
            println!("Changed in this run:");
            for change in &changes {
                println!("  {change}");
            }
        }
        return Ok(match result {
            Ok(()) => {
                println!();
                println!(
                    "Setup finished. The report is in {}",
                    host.report_path().display()
                );
                println!(
                    "The mandalia kernel is not part of this version, so nothing was started."
                );
                0
            }
            Err(step) => {
                eprintln!();
                eprintln!(
                    "Setup stopped at the {} step. Nothing after it was done.",
                    step.as_str()
                );
                if state.resume_pending {
                    RESTART
                } else {
                    FAILED
                }
            }
        });
    }

    if dry_run {
        return Err("--dry-run needs --answers FILE or --defaults".to_string());
    }
    let mut state = saved.unwrap_or_default();
    if resume {
        let _ = host.resume_clear();
        if let Ok(mut manifest) = Manifest::load(&host) {
            let entry = Entry::ResumeAtLogin {
                name: setup::host::RESUME_NAME.to_string(),
            };
            let _ = manifest.forget(&host, &entry);
        }
    } else {
        state.reset_results();
    }
    let report = host.report_path();
    // Setup has its own window when the window program is beside this one.
    if !no_browser && let Some(code) = setup_in_window(root.as_deref(), resume) {
        return Ok(code);
    }
    let state = wizard::run(host, tables, state, !no_browser)?;
    println!();
    if state.status(StepId::Prove) == setup::model::StepStatus::Done {
        println!("Setup is finished. The report is in {}", report.display());
    } else {
        println!("Setup was closed before the last step. Run it again to continue.");
    }
    Ok(0)
}

/// Starts the window program beside this one and waits for it. None when
/// there is no window program, or it would not start.
fn setup_in_window(root: Option<&str>, resume: bool) -> Option<u8> {
    let window = std::env::current_exe()
        .ok()?
        .with_file_name(setup::host::APP_NAME);
    if !window.is_file() {
        return None;
    }
    let mut command = std::process::Command::new(window);
    if let Some(root) = root {
        command.arg("--root").arg(root);
    }
    if resume {
        command.arg("--resume");
    }
    match command.status() {
        Ok(status) => Some(u8::from(!status.success())),
        Err(e) => {
            // Windows refuses to start some programs that are not signed.
            println!("This computer would not start the mandalia window ({e}).");
            println!("Setup is opening in your browser instead.");
            println!();
            None
        }
    }
}

fn doctor(mut args: Args, host: &Host) -> Result<u8, String> {
    let json = args.flag("--json");
    let fix = args.flag("--fix");
    args.done()?;
    let log = Log::new(false);
    let checks = doctor::doctor(host, &Tables::load()?, fix, &log);
    if json {
        let text = serde_json::to_string_pretty(&checks).map_err(|e| e.to_string())?;
        println!("{text}");
    } else {
        for check in &checks {
            println!(
                "[{}] {}: {}",
                steps::verdict_word(check.verdict),
                check.title,
                check.detail
            );
            if !check.fix.is_empty() {
                println!("       {}", check.fix);
            }
        }
    }
    for change in log.changes() {
        println!("Changed: {change}");
    }
    let failed = checks.iter().any(|check| check.verdict == Verdict::Fail);
    Ok(if failed { FAILED } else { 0 })
}

fn ask(question: &str) -> String {
    print!("{question}");
    let _ = std::io::stdout().flush();
    let mut line = String::new();
    let _ = std::io::stdin().read_line(&mut line);
    line.trim().to_string()
}

fn remove(mut args: Args, host: &Host) -> Result<u8, String> {
    let yes = args.flag("--yes");
    let delete_data = args.option("--delete-data")?;
    args.done()?;

    let plan = uninstall::plan(host, delete_data.as_deref())?;
    println!("This will be removed:");
    for line in &plan.remove {
        println!("  {line}");
    }
    if !plan.keep.is_empty() {
        println!("This will be kept:");
        for line in &plan.keep {
            println!("  {line}");
        }
    }
    if !yes && ask("Type yes to go ahead: ") != "yes" {
        println!("Nothing was changed.");
        return Ok(0);
    }

    let outcome = uninstall::run(host, delete_data.as_deref(), &Log::new(false))?;
    println!();
    if outcome.credentials.is_empty() {
        println!("This install held no credentials.");
    } else {
        println!("Uninstalling does not cancel a credential at its provider.");
        println!("This install held these. Revoke each one you no longer need:");
        for meta in &outcome.credentials {
            println!("  {} (fingerprint {})", meta.name, meta.fingerprint);
            println!("      {}", meta.revoke_hint);
        }
    }
    if !outcome.kept.is_empty() {
        println!("Kept:");
        for line in &outcome.kept {
            println!("  {line}");
        }
    }
    if !outcome.deferred.is_empty() {
        println!("Removed a few seconds from now, once this program has ended:");
        for line in &outcome.deferred {
            println!("  {line}");
        }
    }
    if outcome.leftovers.is_empty() {
        println!("Nothing else that setup installed is left on this machine.");
        Ok(0)
    } else {
        println!("Still on this machine, and needing your attention:");
        for line in &outcome.leftovers {
            println!("  {line}");
        }
        Ok(FAILED)
    }
}

/// The roles are data in this program, so they can be read before the kernel
/// that runs them exists.
fn agents(mut args: Args) -> Result<u8, String> {
    let json = args.flag("--json");
    let brief = args.option("--brief")?;
    args.done()?;
    let roles = agents::roles()?;
    if let Some(id) = brief {
        let role = roles
            .iter()
            .find(|role| role.id == id)
            .ok_or_else(|| format!("there is no role called {id}. Try: mandalia agents"))?;
        print!("{}", role.brief);
        return Ok(0);
    }
    if json {
        let text = serde_json::to_string_pretty(&roles).map_err(|e| e.to_string())?;
        println!("{text}");
        return Ok(0);
    }
    for role in &roles {
        println!("{} ({})", role.title, role.id);
        println!("  {}", role.does);
        println!("  Limits: {}.", role.limits());
    }
    println!();
    println!("The mandalia kernel is not part of this version, so no role runs yet.");
    Ok(0)
}

fn secret(mut args: Args, host: &Host) -> Result<u8, String> {
    let action = if args.list.is_empty() {
        String::new()
    } else {
        args.list.remove(0)
    };
    if action != "list" {
        return Err("only `mandalia secret list` is in this version. Credentials are added and removed in the setup wizard.".to_string());
    }
    args.done()?;
    let manifest = Manifest::load(host)?;
    let record = setup::record::Record::load(host)?;
    let mut any = false;
    for entry in &manifest.entries {
        if let Entry::Instance { name, .. } = entry {
            for meta in SecretStore::at(host, &host.instance_dir(name)).list() {
                any = true;
                println!(
                    "{}  instance {name}  fingerprint {}",
                    meta.name, meta.fingerprint
                );
                match record.credentials.get(&meta.name) {
                    Some(seen) => println!("    {}", seen.last_probe.sentence()),
                    None => println!("    Not tested yet."),
                }
                println!("    To revoke: {}", meta.revoke_hint);
            }
        }
    }
    if !any {
        println!("No credentials are stored.");
    }
    Ok(0)
}

fn run(named_setup: bool) -> Result<u8, String> {
    let mut args = Args {
        list: std::env::args().skip(1).collect(),
    };
    let root = args.option("--root")?;
    let names_a_command = args.list.first().is_some_and(|first| {
        !first.starts_with('-') || matches!(first.as_str(), "--help" | "-h" | "--version" | "-V")
    });
    // The download is the installer: with no command it sets up.
    let command = if names_a_command {
        args.list.remove(0)
    } else if named_setup {
        "setup".to_string()
    } else {
        "help".to_string()
    };
    match command.as_str() {
        "setup" => setup(args, root),
        "doctor" => doctor(args, &Host::for_root(root)?),
        "uninstall" => remove(args, &Host::for_root(root)?),
        "secret" => secret(args, &Host::for_root(root)?),
        "agents" => agents(args),
        "version" | "--version" | "-V" => {
            println!("mandalia {VERSION}");
            Ok(0)
        }
        "help" | "--help" | "-h" => {
            println!("{HELP}");
            Ok(0)
        }
        "serve" | "runner" | "supervise" | "instance" | "ticket" | "run" => Err(format!(
            "`mandalia {command}` is not part of this version: the kernel has not been built yet."
        )),
        other => Err(format!(
            "`mandalia {other}` is not a command. Try: mandalia help"
        )),
    }
}

fn main() -> ExitCode {
    // A double-click starts the download with no arguments and under its
    // download name. That, and only that, opens the wizard unasked.
    let named_setup = std::env::current_exe()
        .ok()
        .and_then(|path| path.file_stem().map(|s| s.to_string_lossy().to_lowercase()))
        .is_some_and(|stem| stem.starts_with("mandalia-setup"));
    let double_clicked = named_setup && std::env::args().len() <= 1;
    let code = match run(named_setup) {
        Ok(code) => code,
        Err(message) => {
            eprintln!("mandalia: {message}");
            BROKE
        }
    };
    if double_clicked && code != 0 {
        // The window closes with the program; let the person read the error first.
        ask("Press Enter to close this window.");
    }
    ExitCode::from(code)
}
