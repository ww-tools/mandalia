//! The `mandalia` program: the work engine (`serve`), its client, the installer and their
//! companions. The words it takes are the rows of one table (`table.rs`).
//!
//! Started with no arguments under the name `mandalia-setup-…`, which is what a
//! double-click on the download does, it opens the setup wizard.
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

mod args;
mod data_setup;
mod failure;
mod help;
mod kernel;
mod local;
mod make;
mod offline;
mod output;
mod plain;
mod programs;
mod relay;
mod remote;
mod replay;
mod serve;
mod settings_cmd;
mod sign_in;
mod table;
mod work;

use args::Args;
use failure::Failure;
use kernel::Kernel;
use make::Parsed;
use output::{err, out};
use setup::host::Host;
use setup::model::VERSION;
use std::path::PathBuf;
use std::process::ExitCode;
use table::{Cmd, Local, Run};

/// The options that any command takes.
struct Global {
    data_root: Option<String>,
    instance: String,
    root: Option<String>,
    json: bool,
}

impl Global {
    fn read(args: &mut Args) -> Result<Global, Failure> {
        Ok(Global {
            data_root: args.option("--data-root")?,
            instance: args
                .option("--instance")?
                .unwrap_or_else(|| "home".to_string()),
            root: args.option("--root")?,
            json: args.flag("--json"),
        })
    }

    /// The data folder: the one named, else that of the installed instance.
    fn data(&self) -> Result<PathBuf, Failure> {
        if let Some(data) = &self.data_root {
            return Ok(PathBuf::from(data));
        }
        if !setup::model::valid_id(&self.instance) {
            return Err("that is not the name of an instance".into());
        }
        Ok(Host::for_root(self.root.clone())?.instance_dir(&self.instance))
    }

    fn host(&self) -> Result<Host, Failure> {
        Ok(Host::for_root(self.root.clone())?)
    }
}

/// The options and words of a command, as its row of the table allows them.
fn parse(cmd: &Cmd, args: Vec<String>) -> Result<Parsed, Failure> {
    let mut parsed = Parsed::default();
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        if !arg.starts_with("--") {
            parsed.words.push_back(arg);
            continue;
        }
        let unknown = || {
            Failure::from(format!(
                "an option here is not understood. See: mandalia help {}",
                cmd.name
            ))
        };
        let option = cmd
            .options
            .iter()
            .find(|o| o.name == arg)
            .ok_or_else(unknown)?;
        let value = if option.value.is_empty() {
            String::new()
        } else {
            args.next()
                .ok_or_else(|| Failure::from(format!("{} needs a value", option.name)))?
        };
        parsed.options.push((option.name, value));
    }
    Ok(parsed)
}

fn show_help(words: &str) -> Result<u8, Failure> {
    if words.is_empty() {
        out(help::overview());
        return Ok(0);
    }
    let found = help::matching(words);
    if found.is_empty() {
        return Err("there is no such command. Try: mandalia help".into());
    }
    let texts: Vec<String> = found.iter().map(|c| help::of(c)).collect();
    out(texts.join("\n\n"));
    Ok(0)
}

fn config_file(global: &Global, named: Option<&String>) -> Result<PathBuf, Failure> {
    match named {
        Some(file) => Ok(PathBuf::from(file)),
        None => Ok(global.data()?.join("config.toml")),
    }
}

fn parity(global: &Global) -> Result<u8, Failure> {
    let rows = help::parity();
    if global.json {
        out(serde_json::json!({ "rows": rows }).to_string());
        return Ok(0);
    }
    for row in rows {
        let text = |name: &str| row[name].as_str().unwrap_or("").to_string();
        let control = match row["control"].as_str() {
            Some(id) => format!("app: {id}"),
            None => format!("not in the app: {}", text("automation_only")),
        };
        out(format!("{}  [{}]", text("command"), control));
    }
    Ok(0)
}

/// The one word a command of this kind may take, after its options.
fn one_word(cmd: &Cmd, parsed: &mut Parsed) -> Result<Option<String>, Failure> {
    let takes = !cmd.args.is_empty();
    let word = if takes {
        parsed.words.pop_front()
    } else {
        None
    };
    if parsed.words.is_empty() {
        Ok(word)
    } else {
        Err("there is a word here that is not understood. Try: mandalia help".into())
    }
}

/// The commands whose row of the table says which words they take.
fn run_listed(cmd: &Cmd, what: Local, parsed: &mut Parsed, global: &Global) -> Result<u8, Failure> {
    let word = one_word(cmd, parsed)?;
    let kernel = || global.data().and_then(|data| Kernel::connect(&data));
    match what {
        Local::Stop => serve::stop(&global.data()?),
        Local::ConfigCheck => {
            settings_cmd::check(&config_file(global, word.as_ref())?, global.json)
        }
        Local::ConfigShow => settings_cmd::show(&config_file(global, None)?, global.json),
        Local::Parity => parity(global),
        Local::Blob => {
            let hash = word.ok_or("HASH is needed. See: mandalia help blob")?;
            remote::blob(&kernel()?, &hash)
        }
        Local::Watch => {
            let count = parsed
                .get("--count")
                .map(|n| n.parse().map_err(|_| Failure::from("--count is a number")))
                .transpose()?;
            remote::watch(&kernel()?, count, global.json)
        }
        Local::SignIn | Local::SignOut => {
            let id = word.ok_or("ID is needed. See: mandalia help account")?;
            let data = work::full_path(&global.data()?)?;
            if what == Local::SignIn {
                sign_in::sign_in(&data, &id, parsed.get("--accept-terms").is_some())
            } else {
                sign_in::sign_out(&data, &id)
            }
        }
        Local::Version => {
            out(format!("mandalia {VERSION}"));
            Ok(0)
        }
        Local::Setup
        | Local::Doctor
        | Local::Uninstall
        | Local::SecretList
        | Local::Agents
        | Local::Serve
        | Local::Replay
        | Local::Worker
        | Local::StepPlay
        | Local::Relay
        | Local::Help => Err("this command is not wired".into()),
    }
}

fn run_local(cmd: &Cmd, what: Local, rest: Vec<String>, global: &Global) -> Result<u8, Failure> {
    let args = Args::new(rest);
    match what {
        Local::Setup => match &global.data_root {
            Some(data) => data_setup::setup(args, &PathBuf::from(data), global.root.clone()),
            None => Ok(local::setup(args, global.root.clone())?),
        },
        Local::Doctor => Ok(local::doctor(args, &global.host()?, global.json)?),
        Local::Uninstall => Ok(local::remove(args, &global.host()?)?),
        Local::SecretList => {
            let words = std::iter::once("list".to_string()).chain(args.list);
            Ok(local::secret(Args::new(words.collect()), &global.host()?)?)
        }
        Local::Agents => Ok(local::agents(args, global.json)?),
        Local::Serve => serve::serve(args, &global.data()?),
        Local::Replay => replay::replay(args, &global.data()?),
        Local::Worker => work::run_worker(args, &global.data()?),
        Local::StepPlay => match args.list.as_slice() {
            [file] => work::step_play(file),
            _ => Err("FILE is needed. See: mandalia help step play".into()),
        },
        Local::Relay => relay::run(&parse(cmd, args.list)?),
        Local::Help => show_help(&args.list.join(" ")),
        Local::Stop
        | Local::ConfigCheck
        | Local::ConfigShow
        | Local::Parity
        | Local::Watch
        | Local::Blob
        | Local::SignIn
        | Local::SignOut
        | Local::Version => run_listed(cmd, what, &mut parse(cmd, args.list)?, global),
    }
}

/// The command the first one or two words name, and the words after it.
fn find(words: &[String]) -> Option<(&'static Cmd, Vec<String>)> {
    let by_name = |name: &str| table::COMMANDS.iter().find(|c| c.name == name);
    if let [first, second, rest @ ..] = words
        && let Some(cmd) = by_name(&format!("{first} {second}"))
    {
        return Some((cmd, rest.to_vec()));
    }
    let (first, rest) = words.split_first()?;
    by_name(first).map(|cmd| (cmd, rest.to_vec()))
}

fn run(named_setup: bool) -> Result<u8, Failure> {
    let mut args = Args::new(std::env::args().skip(1).collect());
    let global = Global::read(&mut args)?;
    let mut words = args.list;
    match words.first().map(String::as_str) {
        Some("--help" | "-h") => words[0] = "help".to_string(),
        Some("--version" | "-V") => words[0] = "version".to_string(),
        // The download is the installer: with no command it sets up.
        Some(first) if first.starts_with('-') && named_setup => {
            words.insert(0, "setup".to_string());
        }
        None if named_setup => words.push("setup".to_string()),
        None => words.push("help".to_string()),
        Some(_) => {}
    }
    if words.iter().any(|w| w == "--help") {
        words.retain(|w| w != "--help");
        return show_help(&words.join(" "));
    }
    let Some((cmd, rest)) = find(&words) else {
        let first = words.first().map(String::as_str).unwrap_or_default();
        if words.len() == 1 && !help::matching(first).is_empty() {
            return show_help(first);
        }
        if first == "supervise" {
            return Err("that command is not part of this version yet.".into());
        }
        return Err("that is not a command. Try: mandalia help".into());
    };
    match cmd.run {
        Run::Api(method, path, make, show) => {
            let parsed = parse(cmd, rest)?;
            let kernel = Kernel::connect(&global.data()?)?;
            remote::run(&kernel, (method, path), make, show, parsed, global.json)
        }
        Run::Local(what, _) => run_local(cmd, what, rest, &global),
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
        Err(failure) => {
            if !failure.message.is_empty() {
                err(format!("mandalia: {}", failure.message));
            }
            failure.code
        }
    };
    if double_clicked && code != 0 {
        // The window closes with the program; let the person read the error first.
        local::ask("Press Enter to close this window.");
    }
    ExitCode::from(code)
}
