//! The AI connection of setup: the program, the accounts and their sign-ins. A key is tried
//! with its provider before it is stored, and neither a key nor a typed code goes into an
//! answer, an event or a log line.

use crate::auth::write_private;
use crate::dispatch::{App, Call, unreadable};
use crate::error::ApiError;
use crate::handlers::setup::mark;
use crate::logs::redact;
use crate::types::*;
use crate::vault::{NOT_STORED, Proven, key_value, try_value};
use crate::views::time;
use adapters::sign_in::{Phase, has_leftovers, signed_in};
use config::{Auth, Change, Config, RuntimeAccount};
use domain::command::{Command, NewCredential, ProbeOutcome, ProbeSubject, Reply};
use domain::time::Span;
use domain::types::{AccountId, ForgeId};
use providers::{AuthOption, Login, Mode, OptionKind, Program};
use serde_json::{Map, Value};
use setup::record::terms_version;
use std::collections::BTreeMap;

/// What the last test of each account found, kept for the page. No secret.
const SEEN_FILE: &str = "setup-accounts.json";
const EFFORTS: [&str; 4] = ["small", "standard", "large", "reviewer"];
/// How far ahead an end is told.
const ENDS_SOON: Span = Span::from_days(14);

fn seen(app: &App) -> BTreeMap<String, ProbeResult> {
    std::fs::read(app.config.root.join(SEEN_FILE))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn keep_seen(app: &App, account: &str, found: ProbeResult) -> Result<(), ApiError> {
    let _held = app.files();
    let mut all = seen(app);
    all.insert(account.to_string(), found);
    let unsaved = || ApiError::server("The result of the test could not be kept.");
    let bytes = serde_json::to_vec(&all).map_err(|_| unsaved())?;
    // A provider's answer may say the key back: who it is and its models go to the page.
    let bytes = redact(&bytes, &app.logs.secrets());
    write_private(&app.config.root.join(SEEN_FILE), &bytes).map_err(|_| unsaved())
}

fn meter(mode: Mode) -> &'static str {
    match mode {
        Mode::ApiKey => "money",
        Mode::Subscription => "window",
        Mode::Cloud | Mode::App | Mode::Token | Mode::None => "unknown",
    }
}

fn result_of(mode: Mode, found: Option<&Proven>, ok: bool, message: &str) -> ProbeResult {
    ProbeResult {
        ok,
        identity: found.map(|p| p.identity.clone()).filter(|i| !i.is_empty()),
        models: found.map(|p| p.models.clone()).unwrap_or_default(),
        meter: meter(mode).to_string(),
        missing: Vec::new(),
        message: message.to_string(),
    }
}

/// The option an account of the settings signs in with.
fn option_of<'a>(app: &'a App, account: &RuntimeAccount) -> Option<&'a AuthOption> {
    let mode = account.auth.map(Auth::as_str)?;
    app.vault.catalogue().options().find(|o| {
        o.kind == OptionKind::Runtime
            && o.adapter == account.runtime.as_str()
            && o.mode.as_str() == mode
    })
}

/// A model for each effort. A subscription's models cannot be listed: the names its adapter
/// ranks first are put forward, not checked.
fn proposed(app: &App, option: &AuthOption, models: &[String]) -> Option<BTreeMap<String, String>> {
    let adapter = app.vault.catalogue().adapter(&option.adapter)?;
    let picked: [Option<String>; 4] = if option.mode == Mode::Subscription {
        let r = adapter.models.as_ref()?;
        [&r.small, &r.standard, &r.large, &r.reviewer].map(|words| words.first().cloned())
    } else {
        let p = adapter.propose(models);
        [p.small, p.standard, p.large, p.reviewer]
    };
    EFFORTS
        .iter()
        .zip(picked)
        .map(|(effort, model)| Some(((*effort).to_string(), model?)))
        .collect()
}

fn standing(app: &App, subject: &ProbeSubject, waits_for_sign_in: bool) -> AccountStanding {
    let said = |state: &str, reason: Option<&str>| AccountStanding {
        state: state.to_string(),
        reason: reason.map(str::to_string),
        ends_at: None,
    };
    let soon = app.now().plus(ENDS_SOON);
    let (refused, ends) = app.engine.read(|s| {
        let ends = s
            .credentials()
            .values()
            .filter(|c| c.subject == *subject)
            .filter_map(|c| c.expires_at)
            .min();
        (s.is_refused(subject), ends)
    });
    if waits_for_sign_in {
        said("refused", Some("Not signed in yet."))
    } else if refused {
        said("refused", Some("The sign-in was refused. Replace it."))
    } else if let Some(end) = ends.filter(|end| *end <= soon) {
        AccountStanding {
            ends_at: Some(time(end)),
            ..said("ending", None)
        }
    } else {
        said("ok", None)
    }
}

/// True when the settings name a stored key for the account and there is none.
fn key_is_gone(stored: &[String], account: &RuntimeAccount) -> bool {
    let named = account.api_key.as_deref();
    named
        .and_then(|r| r.strip_prefix("secret:"))
        .is_some_and(|name| !stored.iter().any(|s| s == name))
}

pub(crate) fn accounts(app: &App, config: &Config) -> Vec<AccountState> {
    let found = seen(app);
    // A store that cannot be read says nothing about which key is gone.
    let stored = app.vault.stored().ok();
    let mut all: Vec<AccountState> = config
        .runtime_account
        .iter()
        .filter_map(|a| {
            let id = AccountId::parse(&a.id).ok()?;
            let option = option_of(app, a)?;
            let probe = found.get(&a.id).cloned();
            let models = probe.as_ref().map(|p| p.models.clone()).unwrap_or_default();
            let subscription = option.mode == Mode::Subscription;
            let unsigned = subscription && !signed_in(&app.config.root, &id);
            Some(AccountState {
                id: a.id.clone(),
                option: option.id.clone(),
                provider: a.provider.clone().unwrap_or_default(),
                mode: option.mode.as_str().to_string(),
                proposed: proposed(app, option, &models),
                models_checked: !subscription && !models.is_empty(),
                probe,
                standing: match &stored {
                    Some(stored) if key_is_gone(stored, a) => AccountStanding {
                        state: "refused".to_string(),
                        reason: Some("No key is stored. Add one.".to_string()),
                        ends_at: None,
                    },
                    _ => standing(app, &ProbeSubject::Account(id), unsigned),
                },
            })
        })
        .collect();
    let forges = config
        .forge
        .iter()
        .filter(|f| f.kind != config::ForgeKind::Local);
    all.extend(forges.filter_map(|f| {
        let id = ForgeId::parse(&f.id).ok()?;
        Some(AccountState {
            id: f.id.clone(),
            option: format!("{}.token", f.kind.as_str()),
            provider: f.kind.as_str().to_string(),
            mode: "token".to_string(),
            probe: None,
            proposed: None,
            models_checked: false,
            standing: standing(app, &ProbeSubject::Forge(id), false),
        })
    }));
    all
}

fn program_state(app: &App, program: &Program) -> ProgramState {
    let said = |state: &str, size: Option<u64>| ProgramState {
        name: program.name.clone(),
        version: program.version.clone(),
        state: state.to_string(),
        size_bytes: size,
        done_bytes: None,
        reason: None,
    };
    let Ok(copy) = program.checked_copy(providers::platform_here()) else {
        return said("unnamed", None);
    };
    let size = Some(copy.size);
    let (installing, failure) = app.engine.read(|s| {
        let failure = s.program_failure(&program.name).map(str::to_string);
        (s.program_installing(&program.name), failure)
    });
    if installing {
        ProgramState {
            done_bytes: Some(app.engine.program_progress(&program.name).unwrap_or(0)),
            ..said("installing", size)
        }
    } else if adapters::program::installed(&app.config.root, program) {
        said("installed", size)
    } else if let Some(reason) = failure {
        ProgramState {
            reason: Some(reason),
            ..said("failed", size)
        }
    } else {
        said("not_installed", size)
    }
}

pub(crate) fn programs(app: &App) -> Vec<ProgramState> {
    let adapters = app.vault.catalogue().adapters.iter();
    adapters
        .filter_map(|a| a.program.as_ref())
        .map(|p| program_state(app, p))
        .collect()
}

pub(crate) fn sign_ins(app: &App, config: &Config) -> Vec<SignInState> {
    let Some(desk) = &app.config.sign_ins else {
        return Vec::new();
    };
    config
        .runtime_account
        .iter()
        .filter(|a| a.auth == Some(Auth::Subscription))
        .filter_map(|a| {
            let id = AccountId::parse(&a.id).ok()?;
            let view = desk.view(&id)?;
            let mut link = None;
            let mut reason = None;
            let state = match view.phase {
                Phase::Waiting if view.link.is_some() => {
                    link = view.link;
                    "waiting"
                }
                Phase::Waiting => "starting",
                Phase::Checking => "checking",
                Phase::SignedIn => "done",
                Phase::Cancelled => "cancelled",
                Phase::TimedOut => "timed_out",
                Phase::Failed(why) => {
                    reason = Some(why);
                    "failed"
                }
            };
            Some(SignInState {
                account: a.id.clone(),
                option: option_of(app, a)?.id.clone(),
                state: state.to_string(),
                link,
                reason,
            })
        })
        .collect()
}

/// A command that follows from a request. It goes without the request's number, which covers
/// the request as a whole.
fn tell(app: &App, command: Command) -> Result<(), ApiError> {
    let reply = app.engine.submit(command)?;
    app.wake();
    match reply {
        Reply::Refused(refusal) | Reply::Late(refusal) => Err(ApiError::from(&refusal)),
        Reply::Done
        | Reply::Created(_)
        | Reply::Duplicate(_)
        | Reply::RunStarted(_)
        | Reply::Drafted(_)
        | Reply::Imported { .. }
        | Reply::Assignments(_)
        | Reply::Cancellations(_) => Ok(()),
    }
}

fn answered(app: &App, subject: ProbeSubject, outcome: ProbeOutcome) -> Result<(), ApiError> {
    let epoch = app.engine.read(|s| s.probe_epoch(&subject));
    tell(
        app,
        Command::CredentialProbe {
            subject,
            epoch,
            outcome,
        },
    )
}

/// The option of a request, which can be used and is of the AI kind.
fn chosen<'a>(app: &'a App, body: &SetupStepBody) -> Result<&'a AuthOption, ApiError> {
    let id = body.option.as_deref().ok_or_else(unreadable)?;
    let option = app
        .vault
        .catalogue()
        .find(id)
        .filter(|o| o.kind == OptionKind::Runtime && !o.always_on())
        .ok_or_else(|| ApiError::not_found("There is no such way to connect."))?;
    match &option.not_yet {
        Some(why) => Err(ApiError::conflict(why.clone())),
        None => Ok(option),
    }
}

fn agreed(body: &SetupStepBody) -> Result<(), ApiError> {
    if body.accept_terms == Some(true) {
        Ok(())
    } else {
        Err(ApiError::invalid(&[(
            "accept_terms".to_string(),
            "Read the terms and agree to them first.".to_string(),
        )]))
    }
}

/// The words of an option's terms that an agreement is to, as their record names them.
fn terms_digest(option: &AuthOption) -> Option<String> {
    let terms = option.terms.as_ref()?;
    let text = if terms.note.is_empty() {
        &terms.link
    } else {
        &terms.note
    };
    Some(terms_version(text))
}

/// Records the agreement on its own, for a sign-in made at the command line. Without
/// `accept_terms` it answers whether there is one already.
fn record_terms(app: &App, body: &SetupStepBody) -> Result<(), ApiError> {
    let option = chosen(app, body)?;
    let recorded = terms_digest(option).is_none_or(|digest| {
        let key = format!("{}@{digest}", option.id);
        app.engine.read(|s| s.terms().contains_key(&key))
    });
    if recorded {
        return Ok(());
    }
    accept_terms(app, option, body)
}

/// Records the agreement to an option's terms, when it has any.
fn accept_terms(app: &App, option: &AuthOption, body: &SetupStepBody) -> Result<(), ApiError> {
    let Some(digest) = terms_digest(option) else {
        return Ok(());
    };
    agreed(body)?;
    tell(
        app,
        Command::AcceptTerms {
            option: option.id.clone(),
            digest,
        },
    )
}

fn settings_of(app: &App) -> Result<Config, ApiError> {
    Ok(app.settings.look(&app.engine, app.now())?.1.config)
}

/// The account a request names, as the settings have it.
fn named(
    app: &App,
    call: &mut Call,
    body: &SetupStepBody,
) -> Result<(AccountId, RuntimeAccount), ApiError> {
    let text = body.account.as_deref().ok_or_else(unreadable)?;
    let missing = || ApiError::not_found("There is no such account.");
    let id = AccountId::parse(text).map_err(|_| missing())?;
    let found = settings_of(app)?
        .runtime_account
        .into_iter()
        .find(|a| a.id == text)
        .ok_or_else(missing)?;
    call.concerns("account", text);
    Ok((id, found))
}

/// The first name no account has and no removed account left something under: a stored key
/// or a sign-in folder is not handed to a new account.
fn free_name(app: &App, config: &Config) -> Result<String, ApiError> {
    let stored = app.vault.stored()?;
    let taken = |name: &str| {
        let keys = format!("runtime.{name}.");
        config.runtime_account.iter().any(|a| a.id == name)
            || stored.iter().any(|s| s.starts_with(&keys))
            || AccountId::parse(name).is_ok_and(|id| has_leftovers(&app.config.root, &id))
    };
    Ok(std::iter::once("main".to_string())
        .chain((2..).map(|n| format!("account-{n}")))
        .find(|name| !taken(name))
        .unwrap_or_default())
}

/// True when the named key belongs to an account that signs in: it takes none.
pub(crate) fn takes_no_key(app: &App, config: &Config, name: &str) -> bool {
    let mut pieces = name.splitn(3, '.');
    if pieces.next() != Some("runtime") {
        return false;
    }
    let id = pieces.next().unwrap_or_default();
    let account = config.runtime_account.iter().find(|a| a.id == id);
    account
        .and_then(|a| option_of(app, a))
        .is_some_and(|o| matches!(o.login, Login::InteractiveCommand { .. }))
}

/// Writes the settings block of a new account.
fn add_block(
    app: &App,
    id: &str,
    option: &AuthOption,
    secret: Option<&str>,
) -> Result<(), ApiError> {
    let mut fields = Map::new();
    for (key, value) in [
        ("id", Some(id)),
        ("runtime", Some(option.adapter.as_str())),
        ("provider", Some(option.provider.as_str())),
        ("auth", Some(option.mode.as_str())),
    ] {
        fields.extend(value.map(|v| (key.to_string(), Value::from(v))));
    }
    if let Some(name) = secret {
        fields.insert("api_key".to_string(), Value::from(format!("secret:{name}")));
    }
    let block = Change::AddBlock {
        kind: "runtime_account".to_string(),
        fields,
    };
    app.settings
        .change(&app.engine, &[block], "Added an AI account.", app.now())
}

/// Records a key that was just stored, when the settings have an account or connection for
/// it. `proven`: the provider accepted it just now.
fn record_key(
    app: &App,
    subject: ProbeSubject,
    name: &str,
    option: &AuthOption,
    proven: bool,
) -> Result<(), ApiError> {
    let fingerprint = app.vault.read(name)?.fingerprint();
    tell(
        app,
        Command::CredentialSet(Box::new(NewCredential {
            name: name.to_string(),
            kind: option.mode.as_str().to_string(),
            subject: subject.clone(),
            fingerprint,
            expires_at: None,
            revoke_hint: option.revoke_hint.sentence(),
        })),
    )?;
    if proven {
        answered(app, subject, ProbeOutcome::Passed)?;
    }
    Ok(())
}

fn stored_words(proven: bool) -> &'static str {
    if proven {
        "The provider accepted the key."
    } else {
        "The key is stored. It cannot be tried here."
    }
}

/// After `PUT /secrets/{name}`: a replaced key reaches the records, and lifts a hold.
pub(crate) fn record_stored(
    app: &App,
    call: &mut Call,
    config: &Config,
    name: &str,
    found: Option<&Proven>,
) -> Result<(), ApiError> {
    let proven = found.is_some();
    let mut pieces = name.splitn(3, '.');
    let (kind, id) = (pieces.next(), pieces.next().unwrap_or_default());
    let subject = match kind {
        Some("runtime") if config.runtime_account.iter().any(|a| a.id == id) => {
            AccountId::parse(id).ok().map(ProbeSubject::Account)
        }
        Some("forge") if config.forge.iter().any(|f| f.id == id) => {
            ForgeId::parse(id).ok().map(ProbeSubject::Forge)
        }
        _ => None,
    };
    match (subject, app.vault.option_of(config, name)) {
        (Some(subject), Some(option)) => {
            call.concerns("account", id);
            record_key(app, subject, name, option, proven)?;
            if name.starts_with("runtime.") {
                // What the last test found was about the key that is gone.
                let message = stored_words(proven);
                keep_seen(app, id, result_of(option.mode, found, true, message))?;
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

/// Terms, then the test, then the store, then the settings, then the record: a key that the
/// provider does not take leaves nothing behind.
fn add_account(app: &App, call: &mut Call, body: &SetupStepBody) -> Result<(), ApiError> {
    let option = chosen(app, body)?;
    let Login::Secret { fields } = &option.login else {
        return Err(ApiError::bad_request(
            "This way to connect has its own sign-in, with no key to paste.",
        ));
    };
    let field = fields.first().ok_or_else(unreadable)?;
    let given = body.fields.as_ref().ok_or_else(unreadable)?;
    let value = given.get(&field.name).map_or("", |v| v.trim());
    if value.is_empty() || given.len() != 1 {
        return Err(ApiError::invalid(&[(
            field.name.clone(),
            "Nothing was given.".to_string(),
        )]));
    }
    let secret = key_value(&field.name, value.as_bytes())?;
    accept_terms(app, option, body)?;
    let found = try_value(option, &secret)?;
    let id = free_name(app, &settings_of(app)?)?;
    let subject = ProbeSubject::Account(AccountId::parse(&id).map_err(|_| unreadable())?);
    let name = format!("runtime.{id}.{}", field.name);
    let config = settings_of(app)?;
    app.logs.secrets();
    app.vault.put(&config, &name, value.as_bytes())?;
    app.logs.secrets();
    if let Err(error) = add_block(app, &id, option, Some(&name)) {
        app.vault.remove(&name)?;
        return Err(error);
    }
    call.concerns("account", &id);
    record_key(app, subject, &name, option, found.is_some())?;
    let message = stored_words(found.is_some());
    keep_seen(
        app,
        &id,
        result_of(option.mode, found.as_ref(), true, message),
    )?;
    mark(app, "runtime", true, "An AI account is connected.")
}

/// Tries an account again, and tells the records what came of it.
fn probe(app: &App, call: &mut Call, body: &SetupStepBody) -> Result<(), ApiError> {
    let (id, account) = named(app, call, body)?;
    let option = option_of(app, &account)
        .ok_or_else(|| ApiError::conflict("That account cannot be tried."))?;
    let subject = ProbeSubject::Account(id.clone());
    if option.mode == Mode::Subscription && !signed_in(&app.config.root, &id) {
        // Nothing was signed in, so there is nothing to hold.
        let message = "Not signed in yet.";
        return keep_seen(
            app,
            &account.id,
            result_of(option.mode, None, false, message),
        );
    }
    let (found, ok, message, outcome) = if option.mode == Mode::Subscription {
        let desk = app.config.sign_ins.as_ref().ok_or_else(no_desk)?;
        match desk.probe(&id) {
            Ok(true) => (
                None,
                true,
                "The sign-in works.".to_string(),
                ProbeOutcome::Passed,
            ),
            Ok(false) => (
                None,
                false,
                "The sign-in does not work. Sign in again.".to_string(),
                ProbeOutcome::Rejected,
            ),
            Err(_) => {
                let why = "The sign-in could not be tried just now.".to_string();
                (None, false, why.clone(), ProbeOutcome::Unknown(why))
            }
        }
    } else {
        let field = option.secret_field().ok_or_else(unreadable)?;
        let name = format!("runtime.{id}.{}", field.name);
        let value = app.vault.read(&name)?;
        // A stop between the settings and the record left the key unrecorded.
        if !app.engine.read(|s| s.credentials().contains_key(&name)) {
            record_key(app, subject.clone(), &name, option, false)?;
        }
        match try_value(option, &value) {
            Ok(found) => {
                let ok = found.is_some();
                let message = if ok {
                    "The provider accepted the key."
                } else {
                    "This key cannot be tried here."
                };
                let outcome = if ok {
                    ProbeOutcome::Passed
                } else {
                    ProbeOutcome::Unknown(message.to_string())
                };
                (found, ok, message.to_string(), outcome)
            }
            Err(e) => {
                let outcome = if e.code == "no_connection" {
                    ProbeOutcome::Unknown("it could not be reached".to_string())
                } else {
                    ProbeOutcome::Rejected
                };
                let said = e.message.trim_end_matches(NOT_STORED).trim_end();
                (None, false, said.to_string(), outcome)
            }
        }
    };
    keep_seen(
        app,
        &account.id,
        result_of(option.mode, found.as_ref(), ok, &message),
    )?;
    answered(app, subject, outcome)
}

/// Sets which account and model do the work at each effort that is named.
fn map_effort(app: &App, call: &mut Call, body: &SetupStepBody) -> Result<(), ApiError> {
    let (_, account) = named(app, call, body)?;
    let mapping = body.mapping.as_ref().ok_or_else(unreadable)?;
    let mut changes = BTreeMap::new();
    for (effort, model) in mapping {
        if !EFFORTS.contains(&effort.as_str()) || model.trim().is_empty() {
            return Err(ApiError::invalid(&[(
                effort.clone(),
                "Name a model for small, standard, large or reviewer.".to_string(),
            )]));
        }
        changes.insert(
            format!("profiles.{effort}.account"),
            Value::from(account.id.clone()),
        );
        changes.insert(
            format!("profiles.{effort}.model"),
            Value::from(model.trim()),
        );
    }
    if changes.is_empty() {
        return Err(unreadable());
    }
    app.settings.save(&app.engine, None, &changes, app.now())?;
    mark(app, "runtime", true, "The AI account is chosen.")
}

fn install_program(app: &App, body: &SetupStepBody) -> Result<(), ApiError> {
    let option = chosen(app, body)?;
    let program = app
        .vault
        .catalogue()
        .adapter(&option.adapter)
        .and_then(|a| a.program.as_ref())
        .ok_or_else(|| ApiError::bad_request("This way to connect needs no program."))?;
    agreed(body)?;
    program
        .checked_copy(providers::platform_here())
        .map_err(ApiError::conflict)?;
    let terms = terms_version(&program.terms_link);
    tell(
        app,
        Command::AcceptTerms {
            option: program.terms_item(),
            digest: terms.clone(),
        },
    )?;
    tell(
        app,
        Command::InstallProgram {
            name: program.name.clone(),
            version: program.version.clone(),
            terms,
        },
    )
}

fn no_desk() -> ApiError {
    ApiError::conflict(
        "This computer cannot run the sign-in yet. Check the worker settings, then start again.",
    )
}

/// The account a sign-in is for: the one named, else one of this kind that never signed in,
/// else a new one, whose settings block is written now.
fn sign_in_account(
    app: &App,
    call: &mut Call,
    option: &AuthOption,
    body: &SetupStepBody,
) -> Result<AccountId, ApiError> {
    if body.account.is_some() {
        let (id, account) = named(app, call, body)?;
        return if option_of(app, &account).is_some_and(|o| o.id == option.id) {
            Ok(id)
        } else {
            Err(ApiError::conflict("That account connects in another way."))
        };
    }
    let config = settings_of(app)?;
    let unused = config.runtime_account.iter().find_map(|a| {
        let id = AccountId::parse(&a.id).ok()?;
        let fits = option_of(app, a).is_some_and(|o| o.id == option.id);
        (fits && !signed_in(&app.config.root, &id)).then_some(id)
    });
    let id = match unused {
        Some(id) => id,
        None => {
            let name = free_name(app, &config)?;
            let id = AccountId::parse(&name).map_err(|_| unreadable())?;
            add_block(app, &name, option, None)?;
            id
        }
    };
    call.concerns("account", &id);
    Ok(id)
}

fn sign_in(app: &App, call: &mut Call, body: &SetupStepBody) -> Result<(), ApiError> {
    let option = chosen(app, body)?;
    if !matches!(option.login, Login::InteractiveCommand { .. }) {
        return Err(ApiError::bad_request(
            "This way to connect takes a key, not a sign-in.",
        ));
    }
    let desk = app.config.sign_ins.as_ref().ok_or_else(no_desk)?;
    accept_terms(app, option, body)?;
    let program = app
        .vault
        .catalogue()
        .adapter(&option.adapter)
        .and_then(|a| a.program.as_ref());
    if let Some(program) = program {
        // The installed copy is checked before it is first run on a day.
        let day = app.now().millis().div_euclid(86_400_000);
        let day = u64::try_from(day).unwrap_or_default();
        adapters::program::ready(&app.config.root, program, day).map_err(ApiError::conflict)?;
    }
    let id = sign_in_account(app, call, option, body)?;
    desk.start(&id).map_err(ApiError::conflict)
}

/// The actions of the AI step. False: this is not one of them.
pub(crate) fn run(app: &App, call: &mut Call, body: &SetupStepBody) -> Result<bool, ApiError> {
    // A cancel or a code never waits behind a provider that is slow to answer.
    let _one_at_a_time = matches!(
        body.action.as_str(),
        "add_account" | "probe" | "map_effort" | "sign_in"
    )
    .then(|| app.accounts());
    match body.action.as_str() {
        "add_account" => add_account(app, call, body)?,
        "probe" => probe(app, call, body)?,
        "map_effort" => map_effort(app, call, body)?,
        "accept_terms" => record_terms(app, body)?,
        "install_program" => install_program(app, body)?,
        "sign_in" => sign_in(app, call, body)?,
        "sign_in_code" => {
            let (id, _) = named(app, call, body)?;
            let code = body.code.as_deref().ok_or_else(unreadable)?;
            let desk = app.config.sign_ins.as_ref().ok_or_else(no_desk)?;
            desk.enter_code(&id, code).map_err(ApiError::conflict)?;
        }
        "cancel_sign_in" => {
            let (id, _) = named(app, call, body)?;
            app.config
                .sign_ins
                .as_ref()
                .ok_or_else(no_desk)?
                .cancel(&id);
        }
        _ => return Ok(false),
    }
    Ok(true)
}
