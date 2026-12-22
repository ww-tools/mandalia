//! `account sign-in` and `account sign-out`: the program's own sign-in, for an account of the
//! settings. The work engine picks the result up by itself.

use crate::failure::Failure;
use crate::kernel::{Kernel, refusal};
use crate::output::out;
use crate::serve::stop_flag;
use crate::settings_cmd;
use adapters::containers::{DataRoot, ImageId, engine_target};
use adapters::sign_in::{PROBE_ANSWER, Phase, SIGN_IN_LIMIT, SignInPlace, SignIns, signed_in};
use config::{Auth, Config, RuntimeKind};
use domain::names::PRODUCT;
use domain::types::AccountId;
use providers::{Catalogue, Login, Mode};
use setup::model::Answers;
use std::io::BufRead;
use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::mpsc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// The accounts of the settings that sign in with the program.
pub(crate) fn accounts(config: &Config) -> Vec<AccountId> {
    config
        .runtime_account
        .iter()
        .filter(|a| a.runtime == RuntimeKind::ClaudeCode && a.auth == Some(Auth::Subscription))
        .filter_map(|a| AccountId::parse(&a.id).ok())
        .collect()
}

/// After setup from an answers file: an account that signs in with the program cannot be
/// signed in without the person. Says the command for each one that is not yet, and how setup
/// ends: true when there is one.
pub(crate) fn still_needed(data: &Path, answers: &Answers, catalogue: &Catalogue) -> bool {
    let commands = commands(data, answers, catalogue);
    if commands.is_empty() {
        return false;
    }
    let missing = program_row().is_ok_and(|p| !adapters::program::installed(data, &p));
    if missing {
        out("The AI program is not installed here. Start the program first, then run this,");
        out("after you have read the terms on the page for AI accounts:");
        out(format!("  {}", install_command(data, answers, catalogue)));
    }
    out("Setup cannot sign in for you. Start mandalia, run this, then open the page it shows:");
    for command in &commands {
        out(format!("  {command}"));
    }
    true
}

/// The command that puts the program into the folder, for the first account that signs in
/// with it.
fn install_command(data: &Path, answers: &Answers, catalogue: &Catalogue) -> String {
    let option = answers
        .runtime_account
        .iter()
        .map(|a| a.option.as_str())
        .find(|id| {
            catalogue
                .find(id)
                .is_some_and(|o| matches!(o.login, Login::InteractiveCommand { .. }))
        })
        .unwrap_or_default();
    format!(
        "{PRODUCT} --data-root \"{}\" setup step runtime install_program --option {option} --accept-terms",
        data.display()
    )
}

fn commands(data: &Path, answers: &Answers, catalogue: &Catalogue) -> Vec<String> {
    answers
        .runtime_account
        .iter()
        .filter(|a| {
            catalogue
                .find(&a.option)
                .is_some_and(|o| matches!(o.login, Login::InteractiveCommand { .. }))
        })
        .filter(|a| AccountId::parse(&a.id).is_ok_and(|id| !signed_in(data, &id)))
        .map(|a| {
            format!(
                "{PRODUCT} --data-root \"{}\" account sign-in {}",
                data.display(),
                a.id
            )
        })
        .collect()
}

/// The installed program this release names.
fn program_row() -> Result<providers::Program, String> {
    let catalogue =
        providers::Catalogue::load().map_err(|_| "the list of providers cannot be read")?;
    let program = catalogue
        .adapter("claude-code")
        .and_then(|a| a.program.clone())
        .ok_or("this version names no AI program")?;
    Ok(program)
}

/// Where the containers of a sign-in run, from the settings.
pub(crate) fn place(config: &Config, data: &Path) -> Result<SignInPlace, String> {
    let builtin = &config.runner.builtin;
    Ok(SignInPlace {
        engine: engine_target(&builtin.engine_socket),
        engine_data: match &builtin.data_volume {
            Some(volume) => DataRoot::Volume(volume.clone()),
            None => DataRoot::HostFolder(data.display().to_string()),
        },
        instance: config.instance.name.clone(),
        data_root: data.to_path_buf(),
        image: builtin
            .step_image
            .as_deref()
            .map(ImageId::parse)
            .transpose()
            .map_err(|e| e.to_string())?,
        program: program_row()?,
        launcher: format!("/usr/local/bin/{PRODUCT}"),
        limit: SIGN_IN_LIMIT,
        answer_within: PROBE_ANSWER,
    })
}

/// The sign-ins of the data folder, and the account `id` names when it signs in this way.
fn opened(data: &Path, id: &str) -> Result<(SignIns, AccountId), Failure> {
    let config = settings_cmd::effective_or_default(&data.join("config.toml"))?;
    let account = accounts(&config)
        .into_iter()
        .find(|a| a.to_string() == id)
        .ok_or_else(|| {
            Failure::refused(format!(
                "There is no account \"{id}\" that signs in with the AI program. An account \
                 with a key needs no sign-in."
            ))
        })?;
    let place = place(&config, data).map_err(Failure::refused)?;
    Ok((SignIns::new(place), account))
}

/// Lines the person types, read on their own thread so that a sign-in can end meanwhile.
fn typed() -> mpsc::Receiver<String> {
    let (send, lines) = mpsc::channel();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines() {
            let Ok(line) = line else {
                break;
            };
            if send.send(line).is_err() {
                break;
            }
        }
    });
    lines
}

/// The agreement to the terms of signing in, recorded by the running kernel before anything
/// is signed in. Asks once, unless the command said `--accept-terms`.
fn agreed(data: &Path, id: &str, accepted: bool) -> Result<(), Failure> {
    let catalogue =
        Catalogue::load().map_err(|_| Failure::from("the list of providers cannot be read"))?;
    let Some(option) = catalogue
        .options()
        .find(|o| o.adapter == "claude-code" && o.mode == Mode::Subscription)
    else {
        return Ok(());
    };
    let Some(terms) = &option.terms else {
        return Ok(());
    };
    let kernel = Kernel::connect(data)?;
    let record = |accept: bool| {
        let body = serde_json::json!({
            "action": "accept_terms", "option": option.id, "accept_terms": accept,
        });
        let path = "/api/v1/setup/runtime";
        kernel.command("POST", path, body.to_string().into_bytes())
    };
    let mut reply = record(accepted)?;
    if reply.status == 422 {
        if !terms.note.is_empty() {
            out(&terms.note);
        }
        out(format!("Read the terms: {}", terms.link));
        out("Type yes to agree to them, and press Enter.");
        let mut line = String::new();
        let _ = std::io::stdin().read_line(&mut line);
        if !line.trim().eq_ignore_ascii_case("yes") {
            return Err(Failure::refused(format!(
                "Nothing was signed in. To agree without being asked: {PRODUCT} account \
                 sign-in {id} --accept-terms"
            )));
        }
        reply = record(true)?;
    }
    if reply.status == 200 {
        Ok(())
    } else {
        Err(refusal(reply.status, &reply.body))
    }
}

pub(crate) fn sign_in(data: &Path, id: &str, accepted: bool) -> Result<u8, Failure> {
    let (sign_ins, account) = opened(data, id)?;
    agreed(data, id, accepted)?;
    let told = stop_flag()?;
    // The installed copy is checked before it is first run on a day.
    let today = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() / 86_400);
    let program = program_row().map_err(Failure::refused)?;
    adapters::program::ready(data, &program, today).map_err(Failure::refused)?;
    sign_ins.start(&account).map_err(Failure::refused)?;
    let lines = typed();
    let mut shown = false;
    loop {
        let Some(view) = sign_ins.view(&account) else {
            return Err(Failure::from("the sign-in was lost"));
        };
        if !shown && let Some(link) = &view.link {
            out(view.text.trim_end());
            out(format!("\nOpen this page and sign in:\n{link}"));
            out("Then type the code the page shows here, and press Enter.");
            shown = true;
        }
        match &view.phase {
            Phase::SignedIn => {
                out("Signed in. The work engine notices it within a minute.");
                return Ok(0);
            }
            Phase::Failed(why) => return Err(Failure::refused(why.clone())),
            Phase::Cancelled => return Err(Failure::refused("The sign-in was stopped.")),
            Phase::TimedOut => {
                return Err(Failure::refused(format!(
                    "The sign-in took too long. Start again: {PRODUCT} account sign-in {id}"
                )));
            }
            Phase::Waiting | Phase::Checking => {}
        }
        if told.load(Ordering::SeqCst) {
            sign_ins.cancel(&account);
        }
        match lines.recv_timeout(Duration::from_millis(100)) {
            Ok(code) => {
                if let Err(why) = sign_ins.enter_code(&account, &code) {
                    out(why);
                }
            }
            // Nothing more can be typed: a sign-in that waits for a code cannot go on.
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                if view.phase == Phase::Waiting {
                    sign_ins.cancel(&account);
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
    }
}

pub(crate) fn sign_out(data: &Path, id: &str) -> Result<u8, Failure> {
    let (sign_ins, account) = opened(data, id)?;
    let more = sign_ins.sign_out(&account).map_err(Failure::refused)?;
    out(more.unwrap_or_else(|| "Signed out.".to_string()));
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn setup_names_the_command_for_each_sign_in_it_cannot_make() {
        let catalogue = Catalogue::load().unwrap();
        let text = "[[runtime_account]]\nid = \"plan\"\nruntime = \"claude-code\"\nprovider = \"claude-subscription\"\nauth = \"subscription\"\naccept_terms = true\n\n[[runtime_account]]\nid = \"paid\"\nruntime = \"claude-code\"\nprovider = \"anthropic-api\"\nauth = \"api_key\"\napi_key = \"env:X\"\n";
        let answers = Answers::from_toml(text, &catalogue).unwrap();
        let data = Path::new("data");
        let said = commands(data, &answers, &catalogue);
        assert_eq!(
            said,
            [format!(
                "{PRODUCT} --data-root \"data\" account sign-in plan"
            )]
        );
        assert!(commands(data, &Answers::default(), &catalogue).is_empty());
    }
}
