//! The commands that need no kernel: setup of this computer, doctor, uninstall, the stored
//! keys of an install, and the roles. They read and write files only.

use crate::args::Args;
use crate::failure::{FAILED, RESTART, SIGN_IN};
use crate::{programs, sign_in};
use domain::command::{BriefCheck, BriefInputs};
use domain::output::Criterion;
use domain::types::{CommitSha, GateStage, ProjectId, TicketId};
use setup::host::Host;
use setup::manifest::{Entry, Manifest};
use setup::model::{Answers, Log, State, StepId, Verdict};
use setup::secrets::SecretStore;
use setup::steps::{self, Ctx, Tables};
use setup::{doctor, uninstall, wizard};
use std::io::Write;

pub(crate) fn setup(mut args: Args, root: Option<String>) -> Result<u8, String> {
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
        if result.is_ok() {
            programs::install(&host, &tables, &state.answers, None);
        }
        let data = host.instance_dir(&state.answers.instance.name);
        return Ok(match result {
            Ok(()) if sign_in::still_needed(&data, &state.answers, &tables.catalogue) => SIGN_IN,
            Ok(()) => {
                println!();
                println!(
                    "Setup finished. The report is in {}",
                    host.report_path().display()
                );
                println!("To start the work engine from a script: mandalia serve");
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

pub(crate) fn doctor(mut args: Args, host: &Host, json: bool) -> Result<u8, String> {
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

pub(crate) fn ask(question: &str) -> String {
    print!("{question}");
    let _ = std::io::stdout().flush();
    let mut line = String::new();
    let _ = std::io::stdin().read_line(&mut line);
    line.trim().to_string()
}

pub(crate) fn remove(mut args: Args, host: &Host) -> Result<u8, String> {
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

/// Stand-in values, so that a brief can be read before there is any request.
fn sample_brief() -> BriefInputs {
    BriefInputs {
        project: ProjectId::parse("your-project").ok(),
        request_id: TicketId::parse("YOUR-1").ok(),
        title: "The request's title".to_string(),
        body: "What the request asks for.".to_string(),
        base: CommitSha::parse(&"1".repeat(40)).ok(),
        head: CommitSha::parse(&"2".repeat(40)).ok(),
        failures: 3,
        checks: vec![BriefCheck {
            id: "tests".to_string(),
            stage: GateStage::Full,
            run: "the project's own test command".to_string(),
        }],
        criteria: vec![Criterion::Judgement {
            text: "What has to be true when it is done.".to_string(),
        }],
        ..BriefInputs::default()
    }
}

/// The roles are data in this program, so they can be read before the kernel
/// that runs them exists.
pub(crate) fn agents(mut args: Args, json: bool) -> Result<u8, String> {
    let brief = args.option("--brief")?;
    args.done()?;
    let roles = agents::roles()?;
    if let Some(id) = brief {
        let role = roles
            .iter()
            .find(|role| role.id == id)
            .ok_or_else(|| format!("there is no role called {id}. Try: mandalia agents"))?;
        let brief = agents::brief(role, &sample_brief(), &agents::Read::default())?;
        print!("{}", brief.text);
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
    Ok(0)
}

pub(crate) fn secret(mut args: Args, host: &Host) -> Result<u8, String> {
    let action = if args.list.is_empty() {
        String::new()
    } else {
        args.list.remove(0)
    };
    if action != "list" {
        return Err("this command only lists them: mandalia secret list. To add or remove one, see: mandalia help secrets set".to_string());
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sample_brief_has_no_empty_place() {
        for role in agents::roles().unwrap() {
            let text = agents::brief(&role, &sample_brief(), &agents::Read::default())
                .unwrap()
                .text;
            for empty in [
                ":  on top of",
                "on top of .",
                "failed 0 times",
                "none are set up",
            ] {
                assert!(!text.contains(empty), "{}: {text}", role.id);
            }
        }
    }
}
