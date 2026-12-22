//! The step list. The wizard, an answers file and `--defaults` all call
//! `run_step` with the same state, so all three produce the same install.
//!
//! Every step is check, plan, apply, verify, and can be run again: a step
//! whose work is already done changes nothing. Every change to the machine goes
//! through the host (`host.rs`); nothing here touches a file or a registry value
//! by any other way. What a check says is what is true now: what this run
//! changed goes to the log's list of changes, never into a file.

use crate::checks;
use crate::deps::{self, DependencyTable, Executed, Proof};
use crate::folders;
use crate::host::{BINARY_NAME, COMPANIONS, Host, Lock};
use crate::manifest::{Entry, Manifest};
use crate::model::{
    AccountAnswers, Answers, Check, EngineState, Log, OptionKind, ProbeOutcome, SCHEMA, SecretRef,
    SecretValue, State, StepId, StepStatus, VERSION, Verdict, valid_id,
};
use crate::probe::{run_probe, secret_name};
use crate::record::{EngineSeen, Record, terms_version};
use crate::secrets::{SecretMeta, SecretStore, resolve};
use crate::settings::{self, config_path};
use providers::{AuthOption, Catalogue};
use std::path::{Path, PathBuf};

pub struct Tables {
    pub deps: DependencyTable,
    pub catalogue: Catalogue,
    /// The id of the step image that comes in the package, which the engine is
    /// proved with. None until a package carries one: the proof is then
    /// reported as not possible yet, never as passed.
    pub step_image: Option<String>,
}

impl Tables {
    pub fn load() -> Result<Tables, String> {
        Ok(Tables {
            deps: DependencyTable::load()?,
            catalogue: Catalogue::load()?,
            step_image: None,
        })
    }
}

const WRITE_FIX: &str =
    "Check that the folder can be written to and that the disk has room, then run setup again.";

pub struct Ctx<'a> {
    pub host: &'a Host,
    pub tables: &'a Tables,
    pub state: &'a mut State,
    pub log: &'a Log,
}

/// Saves progress in the state folder, outside the application folder.
pub fn save_state(host: &Host, state: &State, log: &Log) {
    if let Err(e) = state.save(host) {
        log.line(format!("Could not save progress: {e}"));
    }
}

fn who(host: &Host) -> String {
    host.machine().identity().user
}

pub(crate) fn fail(id: &str, title: &str, detail: impl Into<String>) -> Check {
    Check::new(id, title, Verdict::Fail, detail)
}

/// Loads the record, changes it, and saves it if there is an application
/// folder to keep it in. Returns whether the file was written.
pub(crate) fn update_record(host: &Host, change: impl FnOnce(&mut Record)) -> Result<bool, String> {
    let mut record = Record::load(host)?;
    change(&mut record);
    record.save(host).map_err(|e| e.to_string())
}

/// Folders setup writes in, where a write that was stopped may have left a
/// half-written copy of a file.
fn working_folders(host: &Host, instance: &str) -> Vec<PathBuf> {
    let data = host.instance_dir(instance);
    vec![
        host.state_dir(),
        host.install_dir.clone(),
        host.data_dir.clone(),
        data.join("secrets"),
        data,
    ]
}

/// Takes the lock that keeps a second setup out, and holds it until dropped.
pub fn lock(host: &Host) -> Result<Lock, String> {
    host.lock_setup()
}

pub fn run_step(ctx: &mut Ctx<'_>, id: StepId) -> StepStatus {
    let mut written_in = working_folders(ctx.host, &ctx.state.answers.instance.name);
    // An application folder an earlier run chose and was stopped in, before it
    // could list it.
    written_in.extend(ctx.state.folders_to_record.iter().map(PathBuf::from));
    ctx.host.remove_leftovers(&written_in);
    let mut checks = match id {
        StepId::Folders => folders::checks(ctx.host, &ctx.state.answers),
        StepId::Preflight => {
            let measured = checks::measure(ctx.host, &ctx.state.answers, &ctx.tables.deps);
            checks::preflight(ctx.host, &ctx.state.answers, &ctx.tables.deps, &measured)
        }
        StepId::Dependencies => dependencies(ctx),
        StepId::Instance => instance(ctx),
        StepId::Runtime => credentials(ctx, OptionKind::Runtime),
        StepId::Forge => credentials(ctx, OptionKind::Forge),
        StepId::Runners | StepId::Look | StepId::Project => options(ctx, id),
        StepId::Prove => prove(ctx),
    };
    let status = ctx.state.finish_step(id, checks.clone());
    // A step whose progress cannot be kept is not done.
    let Err(e) = ctx.state.save(ctx.host) else {
        return status;
    };
    checks.push(
        fail(
            "progress",
            "Progress",
            format!("Could not save progress: {e}."),
        )
        .fix(WRITE_FIX),
    );
    ctx.state.finish_step(id, checks)
}

/// Runs every step in order and stops at the first that fails.
///
/// What the last run found stands until this one finds something else, so a
/// run that finds the same things writes nothing.
pub fn run_all(ctx: &mut Ctx<'_>) -> Result<(), StepId> {
    // Progress that cannot be read is written afresh by the first step.
    if let Ok(Some(saved)) = State::load(ctx.host) {
        ctx.state.keep_results(saved);
    }
    for id in StepId::ALL {
        ctx.log.line(format!("== {} ==", id.as_str()));
        let status = run_step(ctx, id);
        for record in ctx.state.steps.iter().filter(|r| r.id == id) {
            for check in &record.checks {
                ctx.log.line(format!(
                    "[{}] {}: {}",
                    verdict_word(check.verdict),
                    check.title,
                    check.detail
                ));
                if !check.fix.is_empty() {
                    ctx.log.line(format!("       {}", check.fix));
                }
            }
        }
        if status == StepStatus::Failed {
            // Nothing after it was done, whatever an earlier run found there.
            ctx.state.forget_after(id);
            save_state(ctx.host, ctx.state, ctx.log);
            return Err(id);
        }
    }
    Ok(())
}

/// Every step, with the setup lock held for the whole run. A second setup
/// gets `Err` with a sentence saying the first is running, and does nothing.
pub fn run_locked(ctx: &mut Ctx<'_>) -> Result<Result<(), StepId>, String> {
    let _held = lock(ctx.host)?;
    Ok(run_all(ctx))
}

pub fn verdict_word(verdict: Verdict) -> &'static str {
    match verdict {
        Verdict::Pass => "ok",
        Verdict::Info => "note",
        Verdict::Warn => "warning",
        Verdict::Fail => "FAILED",
        Verdict::NotAvailable => "not available",
    }
}

// ---------------------------------------------------------------- installing mandalia itself

fn folder_entry(path: &Path) -> Entry {
    Entry::Folder {
        path: path.display().to_string(),
    }
}

/// Creates a folder and any missing parents, each recorded before it is made.
fn make_folders(host: &Host, manifest: &mut Manifest, dir: &Path, log: &Log) -> Result<(), String> {
    for folder in host.missing_folders(dir) {
        manifest
            .record(host, folder_entry(&folder))
            .map_err(|e| e.to_string())?;
        host.machine()
            .make_dir(&folder)
            .map_err(|e| format!("{}: {e}", folder.display()))?;
        log.changed(format!("Created the folder {}", folder.display()));
    }
    Ok(())
}

/// Notes a folder the person chose where every later run looks first, before
/// anything is put in it: a run stopped part way is then found again, whatever
/// the next answers say. The note counts only once the manifest is in that
/// folder. It is in setup's own data folder, like the progress, and is listed
/// in the manifest as soon as there is one.
fn note_location(host: &Host, log: &Log) -> Result<(), String> {
    let note = host.location_file();
    let failed = |e: std::io::Error| format!("{}: {e}", note.display());
    if folders::same(&host.install_dir, &host.default_install) {
        // One a stopped run left, for a folder that was given up.
        if host.is_file(&note) {
            host.machine().remove_file(&note).map_err(failed)?;
        }
        return Ok(());
    }
    host.make_dirs(&host.data_dir).map_err(failed)?;
    let text = host.install_dir.display().to_string();
    if host
        .write_if_different(&note, text.as_bytes())
        .map_err(failed)?
    {
        log.changed("Noted where the application is");
    }
    Ok(())
}

/// Puts `mandalia` in the install folder and on the PATH. Returns true if the PATH
/// was changed. Safe to call again, and safe to call after being stopped at any point.
pub(crate) fn ensure_installed(ctx: &mut Ctx<'_>) -> Result<bool, String> {
    let host = ctx.host;
    // The manifest lives in the install folder, so that folder is the one
    // thing made before its own entry can be written. What is about to be made
    // is noted in the progress first, so a stop in between still records it.
    for folder in host.missing_folders(&host.install_dir) {
        let text = folder.display().to_string();
        if !ctx.state.folders_to_record.contains(&text) {
            ctx.state.folders_to_record.push(text);
        }
    }
    if !ctx.state.folders_to_record.is_empty() {
        save_state(host, ctx.state, ctx.log);
    }
    let fresh = !host.is_dir(&host.install_dir);
    host.make_dirs(&host.install_dir)
        .map_err(|e| format!("{}: {e}", host.install_dir.display()))?;
    if fresh {
        ctx.log
            .changed(format!("Created {}", host.install_dir.display()));
    }
    note_location(host, ctx.log)?;
    let mut manifest = Manifest::load(host)?;
    for folder in std::mem::take(&mut ctx.state.folders_to_record) {
        manifest
            .record(host, folder_entry(Path::new(&folder)))
            .map_err(|e| e.to_string())?;
    }
    if !folders::same(&host.install_dir, &host.default_install) {
        make_folders(host, &mut manifest, &host.data_dir, ctx.log)?;
        let file = Entry::File {
            path: host.location_file().display().to_string(),
        };
        manifest.record(host, file).map_err(|e| e.to_string())?;
    }
    save_state(host, ctx.state, ctx.log);

    for name in std::iter::once(BINARY_NAME).chain(COMPANIONS.iter().copied()) {
        let target = host.install_dir.join(name);
        let bytes = host
            .machine()
            .package_file(name)
            .map_err(|e| format!("could not read {name} from the package: {e}"))?;
        let Some(bytes) = bytes else {
            if name == BINARY_NAME {
                return Err(format!("{name} is missing from the package"));
            }
            continue;
        };
        let file = Entry::File {
            path: target.display().to_string(),
        };
        manifest.record(host, file).map_err(|e| e.to_string())?;
        let written = host.write_if_different(&target, &bytes).map_err(|e| {
            format!(
                "could not copy mandalia into {}: {e}",
                host.install_dir.display()
            )
        })?;
        if written {
            ctx.log
                .changed(format!("Copied {name} to {}", target.display()));
        }
    }
    let on_path = host
        .path_contains(&host.install_dir)
        .map_err(|e| format!("could not read your PATH: {e}"))?;
    if on_path {
        return Ok(false);
    }
    let entry = Entry::PathEntry {
        dir: host.install_dir.display().to_string(),
    };
    manifest.record(host, entry).map_err(|e| e.to_string())?;
    let changed = host
        .path_add(&host.install_dir)
        .map_err(|e| format!("could not change your PATH: {e}"))?;
    if changed {
        ctx.log
            .changed(format!("Added {} to your PATH", host.install_dir.display()));
    }
    Ok(changed)
}

// ---------------------------------------------------------------- dependencies

/// Installs or starts the container engine. This is what the wizard's
/// Install button does, after the deployer has read the plan.
pub fn install_dependency(ctx: &mut Ctx<'_>, accept_terms: bool) -> Result<Executed, String> {
    let platform = ctx.host.machine().system().as_str();
    let row =
        ctx.tables.deps.row(platform).cloned().ok_or_else(|| {
            format!("This version cannot install a container engine on {platform}.")
        })?;
    let report = deps::report(&row, &deps::detect(ctx.host, &row));
    if report.plan.is_empty() {
        return Ok(Executed::Done);
    }
    if report.needs_terms && !accept_terms {
        return Err(format!(
            "Read and accept the {} licence first. Setup never accepts a licence for you.",
            row.name
        ));
    }
    // A restart may follow, and setup can only resume from an installed mandalia.
    ensure_installed(ctx)?;
    if report.needs_terms {
        let version = terms_version(&format!("{}\n{}", row.licence_url, row.licence_note));
        let (person, at) = (who(ctx.host), ctx.host.machine().now());
        update_record(ctx.host, |record| {
            record.accept(&row.id, &version, &person, at);
        })?;
    }
    let mut manifest = Manifest::load(ctx.host)?;
    // Noted before it starts: stopped in the middle, the next run still knows
    // that a restart is owed.
    let restarts = deps::restarts(&report.plan);
    if restarts {
        ctx.state.resume_pending = true;
        save_state(ctx.host, ctx.state, ctx.log);
    }
    let done = deps::execute(ctx.host, &row, &report.plan, &mut manifest, ctx.log);
    if done.is_err() && restarts {
        ctx.state.resume_pending = false;
        save_state(ctx.host, ctx.state, ctx.log);
    }
    let done = done?;
    ctx.state.resume_pending = done == Executed::RestartNeeded;
    save_state(ctx.host, ctx.state, ctx.log);
    Ok(done)
}

fn engine_proof(ctx: &Ctx<'_>, row: &deps::EngineRow, client: &str) -> Check {
    let title = "Container engine";
    let version = ctx
        .state
        .dependency
        .as_ref()
        .map(|d| d.version.clone())
        .unwrap_or_default();
    let image = ctx.tables.step_image.as_deref();
    match deps::verify(ctx.host, row, client, image, ctx.log) {
        Proof::Passed => Check::new(
            "engine",
            title,
            Verdict::Pass,
            format!(
                "{} {version} is running. A test container started, wrote to a volume and resolved a name on the network.",
                row.name
            ),
        ),
        Proof::CannotCheckYet => Check::new(
            "engine",
            title,
            Verdict::NotAvailable,
            format!(
                "{} {version} is running and new enough, but whether it can run a container cannot be checked yet: the step image that comes in the package is not part of this version, and setup never pulls one.",
                row.name
            ),
        ),
        Proof::Failed(e) => {
            fail("engine", title, format!("{} answers, but {e}", row.name)).fix(format!(
                "Open {} and look for an error there, then check again.",
                row.name
            ))
        }
    }
}

fn dependencies(ctx: &mut Ctx<'_>) -> Vec<Check> {
    let title = "Container engine";
    let host = ctx.host;
    let platform = host.machine().system().as_str();
    let Some(row) = ctx.tables.deps.row(platform).cloned() else {
        ctx.state.dependency = None;
        return vec![
            fail(
                "engine",
                title,
                format!("This version cannot find or install a container engine on {platform}."),
            )
            .fix("Run setup on Windows, macOS or Linux."),
        ];
    };
    // A download folder an earlier, stopped run left behind.
    let scratch = host.machine().temp_dir();
    if host.is_dir(&scratch) {
        let _ = host.machine().remove_tree(&scratch);
    }

    let resumed = ctx.state.resume_pending;
    // The sign-in that was to follow a restart has happened: no restart is owed
    // any more, whatever the engine does now.
    if resumed && !host.resume_waiting() {
        ctx.state.resume_pending = false;
    }
    let wants_install = ctx.state.answers.dependencies.install_missing;
    let accept = ctx.state.answers.dependencies.accept_terms;
    let mut install_error = None;
    if wants_install
        && deps::detect(host, &row).server_version.is_none()
        && let Err(e) = install_dependency(ctx, accept)
    {
        install_error = Some(e);
    }

    let facts = deps::detect(host, &row);
    let mut report = deps::report(&row, &facts);
    // Waiting with nothing noted: Install was pressed again before the restart.
    if facts.server_version.is_some()
        && (resumed || ctx.state.resume_pending || host.resume_waiting())
    {
        // An engine answers, too old or not: the restart is over and the entry
        // has done its work.
        ctx.state.resume_pending = false;
        let _ = host.resume_clear();
    }
    if ctx.state.resume_pending {
        report.state = EngineState::RestartNeeded;
    }
    ctx.state.dependency = Some(report.clone());

    let check = match (report.state, &facts.client) {
        (EngineState::Running, Some(client)) => engine_proof(ctx, &row, client),
        (EngineState::Running, None) | (EngineState::Stopped, _) => fail(
            "engine",
            title,
            format!("{} is installed but not running.", row.name),
        )
        .fix("Start it, then check again."),
        (EngineState::TooOld, _) => fail("engine", title, report.plan_text.join(" "))
            .fix(format!("Update {}, then check again.", row.name)),
        (EngineState::Missing, _) => fail(
            "engine",
            title,
            install_error
                .take()
                .unwrap_or_else(|| format!("{} is not installed.", row.name)),
        )
        .fix("Install it from this page."),
        (EngineState::RestartNeeded, _) => fail(
            "engine",
            title,
            "The computer must restart before the next part can be installed.",
        )
        .fix("Restart the computer. Setup opens again when you sign in."),
    };
    let mut checks = vec![check];
    if let Some(e) = install_error {
        checks.push(
            fail("engine-install", "Install", e)
                .fix("Put right what it says, then run setup again."),
        );
    }
    checks
}

// ---------------------------------------------------------------- instance

fn instance_marker(host: &Host, dir: &Path) -> PathBuf {
    let _ = host;
    dir.join("instance.json")
}

/// Creates the projects folder if it is missing.
fn make_projects_home(host: &Host, answers: &Answers, log: &Log) -> Result<(), String> {
    let home = folders::projects_home(host, answers);
    if host.is_dir(&home) {
        return Ok(());
    }
    let mut manifest = Manifest::load(host)?;
    if let Some(parent) = home.parent() {
        make_folders(host, &mut manifest, parent, log)?;
    }
    let entry = Entry::ProjectsFolder {
        path: home.display().to_string(),
    };
    manifest.record(host, entry).map_err(|e| e.to_string())?;
    host.machine()
        .make_dir(&home)
        .map_err(|e| format!("{}: {e}", home.display()))?;
    log.changed(format!("Created the projects folder {}", home.display()));
    Ok(())
}

fn answer_problems(answers: &Answers) -> Option<Check> {
    let problems = answers.problems();
    (!problems.is_empty())
        .then(|| fail("answers", "Answers", problems.join(" ")).fix("Correct them, then continue."))
}

/// Creates the instance's data root, its marker and its config.
fn make_instance(host: &Host, answers: &Answers, tables: &Tables, log: &Log) -> Result<(), String> {
    let dir = host.instance_dir(&answers.instance.name);
    let mut manifest = Manifest::load(host)?;
    if let Some(parent) = dir.parent() {
        make_folders(host, &mut manifest, parent, log)?;
    }
    if !host.is_dir(&dir) {
        let entry = Entry::Instance {
            name: answers.instance.name.clone(),
            path: dir.display().to_string(),
        };
        manifest.record(host, entry).map_err(|e| e.to_string())?;
        host.machine()
            .make_dir(&dir)
            .map_err(|e| format!("{}: {e}", dir.display()))?;
        log.changed(format!("Created the data root {}", dir.display()));
    }
    // What the marker says is the same every time: no date, no version.
    let marker = serde_json::json!({ "schema": SCHEMA, "name": answers.instance.name });
    let text = serde_json::to_string_pretty(&marker).map_err(|e| e.to_string())? + "\n";
    let marker_path = instance_marker(host, &dir);
    host.write_if_different(&marker_path, text.as_bytes())
        .map_err(|e| format!("{}: {e}", marker_path.display()))?;
    settings::write_settings(host, answers, tables, log)?;
    settings::write_personal(host, answers, log).map(|_| ())
}

fn instance(ctx: &mut Ctx<'_>) -> Vec<Check> {
    if let Some(check) = answer_problems(&ctx.state.answers) {
        return vec![check];
    }
    let answers = ctx.state.answers.clone();
    let host = ctx.host;
    let misplaced = folders::problems(host, &answers);
    if !misplaced.is_empty() {
        return vec![
            fail("folders", "Folders", misplaced.join(" "))
                .fix("Go back to the Folders page and change it."),
        ];
    }
    if !checks::port_is_free(host, &answers.instance.listen) {
        return vec![
            fail(
                "port",
                "Port",
                format!("{} is in use by another program.", answers.instance.listen),
            )
            .fix("Choose another port."),
        ];
    }
    let mut checks = Vec::new();

    if let Err(e) = ensure_installed(ctx) {
        return vec![fail("install", "Install mandalia", e).fix(
            "If the folder cannot be written to, go back to the Folders page and choose another.",
        )];
    }
    checks.push(Check::new(
        "install",
        "Install mandalia",
        Verdict::Pass,
        format!("mandalia {VERSION} is in {}.", host.install_dir.display()),
    ));
    checks.push(Check::new(
        "path",
        "PATH",
        Verdict::Pass,
        "mandalia is on your PATH. A terminal opened from now on can run mandalia.",
    ));

    let dir = host.instance_dir(&answers.instance.name);
    match make_instance(host, &answers, ctx.tables, ctx.log) {
        Ok(()) => checks.push(Check::new(
            "config",
            "Instance",
            Verdict::Pass,
            format!(
                "Instance \"{}\" is in {}. Its config.toml is up to date.",
                answers.instance.name,
                dir.display()
            ),
        )),
        Err(e) => {
            checks.push(fail("config", "Instance", e).fix(WRITE_FIX));
            return checks;
        }
    }
    let home = folders::projects_home(host, &answers);
    match make_projects_home(host, &answers, ctx.log) {
        Ok(()) => checks.push(Check::new(
            "projects",
            "Projects folder",
            Verdict::Pass,
            format!(
                "{} is in place. {} noted in the configuration.",
                home.display(),
                match answers.folders.repositories.len() {
                    0 => "No project you already have is".to_string(),
                    1 => "1 project you already have is".to_string(),
                    n => format!("{n} projects you already have are"),
                }
            ),
        )),
        Err(e) => {
            checks.push(
                fail("projects", "Projects folder", e)
                    .fix("Go back to the Folders page and choose another folder."),
            );
            return checks;
        }
    }
    checks.push(Check::new(
        "kernel",
        "Kernel",
        Verdict::NotAvailable,
        "Not started. The mandalia kernel is not part of this version, so there is nothing to start yet. Everything it will need is in place.",
    ));
    checks
}

// ---------------------------------------------------------------- credentials

pub struct CredentialRequest {
    pub kind: OptionKind,
    pub account: String,
    pub option: String,
    pub accept_terms: bool,
}

fn store_for<'a>(host: &'a Host, answers: &Answers) -> Result<SecretStore<'a>, String> {
    let dir = host.instance_dir(&answers.instance.name);
    if host.is_file(&instance_marker(host, &dir)) {
        Ok(SecretStore::at(host, &dir))
    } else {
        Err(
            "Finish the Instance page first: the secret store lives in the instance folder."
                .to_string(),
        )
    }
}

fn find_option<'a>(
    catalogue: &'a Catalogue,
    id: &str,
    kind: OptionKind,
) -> Result<&'a AuthOption, String> {
    catalogue
        .find(id)
        .filter(|option| option.kind == kind && !option.always_on())
        .ok_or_else(|| format!("\"{id}\" is not an option this version offers here."))
}

/// Tests a credential with its provider and stores it only if the test
/// allows. An `Err` means the request itself was wrong; a refused or
/// untestable credential comes back as an outcome, with nothing stored.
pub fn add_credential(
    ctx: &mut Ctx<'_>,
    request: &CredentialRequest,
    value: &SecretValue,
) -> Result<ProbeOutcome, String> {
    let option = find_option(&ctx.tables.catalogue, &request.option, request.kind)?.clone();
    if !valid_id(&request.account) {
        return Err(
            "The account name must be 1 to 32 lower-case letters, digits or hyphens.".to_string(),
        );
    }
    if let Some(why) = &option.not_yet {
        return Err(why.clone());
    }
    let field = option.secret_field().cloned();
    if let Some(field) = &field
        && value.is_empty()
    {
        return Err(format!("Enter the {} first.", field.label.to_lowercase()));
    }
    if !option.terms_note().is_empty() && !request.accept_terms {
        return Err("Read the note for this option and accept it first.".to_string());
    }
    let host = ctx.host;
    let mut secret = String::new();
    let mut noted = None;
    let outcome = match &field {
        // The program's own sign-in: there is nothing to test or keep here.
        None => {
            forget_stored(ctx, request.kind, &request.account)?;
            sign_in_later()
        }
        Some(field) => {
            let store = store_for(host, &ctx.state.answers)?;
            let outcome = run_probe(&option.probe, value);
            if !outcome.storable() {
                return Ok(outcome);
            }
            let name = secret_name(request.kind, &request.account, field);
            let meta = SecretMeta {
                name: name.clone(),
                kind: request.kind,
                account: request.account.clone(),
                option: option.id.clone(),
                fingerprint: value.fingerprint(),
                revoke_hint: option.revoke_hint.sentence(),
                expiry: option.expiry.sentence().to_string(),
            };
            let stored = store
                .set(meta, value)
                .map_err(|e| format!("The credential could not be stored: {e}"))?;
            if stored {
                ctx.log.changed(format!("Stored the credential {name}"));
            }
            secret = SecretRef::Store(name.clone()).to_string();
            noted = Some(name);
            outcome
        }
    };
    let (person, at) = (who(host), host.machine().now());
    let version = terms_version(option.terms_note());
    update_record(host, |record| {
        if !option.terms_note().is_empty() {
            record.accept(&option.id, &version, &person, at);
        }
        if let Some(name) = &noted {
            record.note_probe(name, outcome.clone(), at);
        }
    })?;
    let accounts = ctx.state.answers.accounts_mut(request.kind);
    let account = AccountAnswers {
        id: request.account.clone(),
        option: option.id.clone(),
        accept_terms: request.accept_terms,
        secret,
    };
    // In its place, so the saved answers keep their order.
    match accounts.iter_mut().find(|a| a.id == account.id) {
        Some(known) => *known = account,
        None => accounts.push(account),
    }
    settings::write_settings(host, &ctx.state.answers, ctx.tables, ctx.log)?;
    save_state(host, ctx.state, ctx.log);
    Ok(outcome)
}

/// An account that now signs in with the program leaves behind no value it
/// had stored, unless another account names it.
fn forget_stored(ctx: &mut Ctx<'_>, kind: OptionKind, account: &str) -> Result<(), String> {
    let host = ctx.host;
    // Before the Instance page there is no store, so nothing is in it.
    let Ok(store) = store_for(host, &ctx.state.answers) else {
        return Ok(());
    };
    for meta in store.list() {
        let shared = [OptionKind::Runtime, OptionKind::Forge]
            .into_iter()
            .flat_map(|k| ctx.state.answers.accounts(k).iter().map(move |a| (k, a)))
            .any(|(k, a)| {
                (k != kind || a.id != account) && a.secret == format!("secret:{}", meta.name)
            });
        if meta.kind != kind || meta.account != account || shared {
            continue;
        }
        store.remove(&meta.name).map_err(|e| e.to_string())?;
        update_record(host, |record| {
            record.credentials.remove(&meta.name);
        })?;
        ctx.log.changed(format!(
            "Removed the stored credential {}. It still works at its provider until you cancel it there: {}",
            meta.name, meta.revoke_hint
        ));
    }
    Ok(())
}

/// The program's own sign-in: there is nothing for setup to test or keep.
fn sign_in_later() -> ProbeOutcome {
    ProbeOutcome::Unproven {
        reason: "You sign in after setup, in mandalia itself. Until then no step can use this account. Setup keeps nothing of the sign-in."
            .to_string(),
    }
}

/// Takes an account out of the config and its credential out of the store.
/// It does not cancel the credential at its provider.
pub fn remove_credential(ctx: &mut Ctx<'_>, kind: OptionKind, account: &str) -> Result<(), String> {
    let host = ctx.host;
    let store = store_for(host, &ctx.state.answers)?;
    let accounts = ctx.state.answers.accounts_mut(kind);
    let Some(position) = accounts.iter().position(|a| a.id == account) else {
        return Err("There is no account by that name.".to_string());
    };
    let removed = accounts.remove(position);
    if let Ok(SecretRef::Store(name)) = SecretRef::parse(&removed.secret) {
        store.remove(&name).map_err(|e| e.to_string())?;
        update_record(host, |record| {
            record.credentials.remove(&name);
        })?;
    }
    settings::write_settings(host, &ctx.state.answers, ctx.tables, ctx.log)?;
    save_state(host, ctx.state, ctx.log);
    Ok(())
}

pub(crate) fn outcome_check(id: &str, title: &str, outcome: &ProbeOutcome) -> Check {
    let detail = outcome.sentence();
    match outcome {
        ProbeOutcome::Proven { .. } => Check::new(id, title, Verdict::Pass, detail),
        ProbeOutcome::Unproven { .. } => Check::new(id, title, Verdict::Warn, detail),
        ProbeOutcome::Rejected { .. } | ProbeOutcome::NoAccess { .. } => {
            fail(id, title, detail).fix("Replace the credential, or remove the account.")
        }
        ProbeOutcome::Unreachable { .. } => Check::new(id, title, Verdict::Warn, detail),
    }
}

/// An account the program signs in itself: nothing is tested or stored.
fn sign_in_check(
    ctx: &mut Ctx<'_>,
    id: &str,
    title: &str,
    account: &AccountAnswers,
    option: &AuthOption,
) -> Check {
    if !account.secret.is_empty() {
        let why = "This way of signing in takes no reference: the program signs in itself.";
        return fail(id, title, why).fix("Remove the account, then add it again.");
    }
    // Adding it again writes only what is not there yet.
    let request = CredentialRequest {
        kind: option.kind,
        account: account.id.clone(),
        option: option.id.clone(),
        accept_terms: account.accept_terms,
    };
    let added = add_credential(ctx, &request, &SecretValue::new(String::new()));
    match added {
        Ok(outcome) => outcome_check(id, title, &outcome),
        Err(e) => fail(id, title, e).fix("Put right what it says, then run setup again."),
    }
}

fn credentials(ctx: &mut Ctx<'_>, kind: OptionKind) -> Vec<Check> {
    if let Some(check) = answer_problems(&ctx.state.answers) {
        return vec![check];
    }
    let mut accounts = ctx.state.answers.accounts(kind).clone();
    // Those that bring a key from a variable or a file go first, so that one that
    // names it in the store finds it there on the first run.
    accounts.sort_by_key(|a| matches!(SecretRef::parse(&a.secret), Ok(SecretRef::Store(_))));
    if accounts.is_empty() {
        return vec![match kind {
            OptionKind::Runtime => Check::new(
                "scripted",
                "AI provider",
                Verdict::Info,
                "None added. Only the scripted test runtime is configured, which calls no model.",
            ),
            OptionKind::Forge => Check::new(
                "local",
                "Code host",
                Verdict::Info,
                "Local only. Repositories stay on this machine.",
            ),
        }];
    }
    let mut checks = Vec::new();
    for account in accounts {
        let id = format!("{}-{}", kind.as_str(), account.id);
        let option = match find_option(&ctx.tables.catalogue, &account.option, kind) {
            Ok(option) => option.clone(),
            Err(e) => {
                checks.push(
                    fail(&id, &account.id, e)
                        .fix("Remove the account, then add it again with a choice setup offers."),
                );
                continue;
            }
        };
        let title = format!("{} ({})", option.label, account.id);
        let host = ctx.host;
        if option.secret_field().is_none() {
            checks.push(sign_in_check(ctx, &id, &title, &account, &option));
            continue;
        }
        let store = match store_for(host, &ctx.state.answers) {
            Ok(store) => store,
            Err(e) => {
                checks.push(fail(&id, &title, e).fix("Go back to the Instance page."));
                continue;
            }
        };
        let reference = match SecretRef::parse(&account.secret) {
            Ok(reference) => reference,
            Err(e) => {
                checks.push(fail(&id, &title, e).fix("Enter the credential again."));
                continue;
            }
        };
        let value = match resolve(host, &reference, &store) {
            Ok(value) => value,
            Err(e) => {
                checks.push(fail(&id, &title, e).fix("Enter the credential again."));
                continue;
            }
        };
        let outcome = match reference {
            // Already in the store: test it again and note the result.
            SecretRef::Store(name) => {
                let outcome = run_probe(&option.probe, &value);
                let at = host.machine().now();
                // What is noted under a name is the test of the account it was
                // stored for. Another that names it too would take turns.
                let anothers = store.list().iter().any(|meta| {
                    meta.name == name && (meta.kind != kind || meta.account != account.id)
                });
                if anothers {
                    Ok(outcome)
                } else {
                    update_record(host, |record| {
                        record.note_probe(&name, outcome.clone(), at);
                    })
                    .map(|_| outcome)
                }
            }
            // Named by an answers file: test it and copy it into the store.
            SecretRef::Env(_) | SecretRef::File(_) => {
                let request = CredentialRequest {
                    kind,
                    account: account.id.clone(),
                    option: option.id.clone(),
                    accept_terms: account.accept_terms,
                };
                add_credential(ctx, &request, &value)
            }
        };
        checks.push(match outcome {
            Ok(outcome) => outcome_check(&id, &title, &outcome),
            Err(e) => fail(&id, &title, e).fix("Put right what it says, then run setup again."),
        });
    }
    checks
}

// ---------------------------------------------------------------- options

fn options(ctx: &mut Ctx<'_>, id: StepId) -> Vec<Check> {
    if let Some(check) = answer_problems(&ctx.state.answers) {
        return vec![check];
    }
    // "Make it yours" changes nothing on the computer: the choices are written
    // to personal.toml when the instance makes the data root. The name is never
    // repeated here, because a check is saved and printed.
    if id == StepId::Look {
        let look = &ctx.state.answers.look;
        return vec![Check::new(
            id.as_str(),
            "Look",
            Verdict::Info,
            format!(
                "Colours {}, light {}, typefaces {}, text size {}. Saved in personal.toml when the instance is made.",
                look.colours, look.light, look.typefaces, look.text_size
            ),
        )];
    }
    let answers = &ctx.state.answers;
    let saved = match settings::write_settings(ctx.host, answers, ctx.tables, ctx.log) {
        Ok(_) => "Saved in config.toml.",
        Err(e) => return vec![fail(id.as_str(), "Options", e).fix(WRITE_FIX)],
    };
    let (title, detail) = match id {
        StepId::Runners => (
            "Built-in runner",
            format!("Capacity {}. {saved}", answers.runner.capacity),
        ),
        StepId::Project if answers.project.url.is_empty() => (
            "First project",
            "None. Add one whenever you like.".to_string(),
        ),
        StepId::Project => (
            "First project",
            format!(
                "{} is noted. {saved} It is added to the kernel when there is one.",
                answers.project.url
            ),
        ),
        StepId::Look
        | StepId::Folders
        | StepId::Preflight
        | StepId::Dependencies
        | StepId::Instance
        | StepId::Runtime
        | StepId::Forge
        | StepId::Prove => ("Options", saved.to_string()),
    };
    vec![Check::new(id.as_str(), title, Verdict::Info, detail)]
}

// ---------------------------------------------------------------- prove

/// Files setup wrote that a secret must never appear in.
fn written_files(host: &Host, answers: &Answers) -> Vec<PathBuf> {
    let dir = host.instance_dir(&answers.instance.name);
    vec![
        config_path(host, answers),
        instance_marker(host, &dir),
        dir.join("secrets").join("index.json"),
        host.state_path(),
        host.manifest_path(),
        host.record_path(),
        host.report_path(),
    ]
}

/// Paths of setup's own files that contain a stored secret. Must be empty.
pub fn leaked_into(host: &Host, answers: &Answers) -> Vec<PathBuf> {
    let store = SecretStore::at(host, &host.instance_dir(&answers.instance.name));
    let values: Vec<SecretValue> = store
        .list()
        .iter()
        .filter_map(|meta| store.read(&meta.name).ok())
        .filter(|value| !value.is_empty())
        .collect();
    written_files(host, answers)
        .into_iter()
        .filter(|path| {
            host.read_text(path)
                .is_ok_and(|text| values.iter().any(|value| text.contains(value.expose())))
        })
        .collect()
}

/// The report says what is true now. What changed in a run is printed by the
/// command that ran it and is not kept, so a run that changes nothing leaves
/// this file as it was.
pub(crate) fn render_report(host: &Host, state: &State) -> String {
    let answers = &state.answers;
    let dir = host.instance_dir(&answers.instance.name);
    let record = Record::load(host).unwrap_or_default();
    let mut out = format!(
        "# mandalia setup report\n\nmandalia {VERSION}, instance \"{}\".\n\n\
         - Program: {}\n- Instance folder: {}\n- Projects folder: {}\n- Install manifest: {}\n\n",
        answers.instance.name,
        host.binary_path().display(),
        dir.display(),
        folders::projects_home(host, answers).display(),
        host.manifest_path().display(),
    );
    for repository in folders::repositories(answers) {
        out.push_str(&format!(
            "- Project \"{}\": {}\n",
            repository.id,
            repository.path.display()
        ));
    }
    if !answers.folders.repositories.is_empty() {
        out.push('\n');
    }
    out.push_str("## What this version does not do\n\n");
    out.push_str(
        "The mandalia kernel is not part of this version. Setup installed the program, proved the \
         container engine where it could, tested and stored your credentials and wrote the configuration. \
         It did not start a kernel and did not run the smoke test, because there is nothing \
         to run them with yet.\n\n",
    );
    out.push_str("## Checks\n\n");
    for step in &state.steps {
        out.push_str(&format!("### {} ({:?})\n\n", step.id.as_str(), step.status));
        if step.checks.is_empty() {
            out.push_str("No checks were run.\n\n");
        }
        for check in &step.checks {
            out.push_str(&format!(
                "- **{}** [{}]: {}",
                check.title,
                verdict_word(check.verdict),
                check.detail
            ));
            if !check.fix.is_empty() {
                out.push_str(&format!(" {}", check.fix));
            }
            out.push('\n');
        }
        out.push('\n');
    }
    out.push_str("## Credentials\n\n");
    let secrets = SecretStore::at(host, &dir).list();
    if secrets.is_empty() {
        out.push_str("None stored.\n\n");
    }
    for meta in &secrets {
        let last = record.credentials.get(&meta.name).map_or_else(
            || "Not tested yet.".to_string(),
            |seen| seen.last_probe.sentence(),
        );
        out.push_str(&format!(
            "- `{}` (fingerprint {}): {}\n  - To revoke: {}\n",
            meta.name, meta.fingerprint, last, meta.revoke_hint
        ));
    }
    if !record.terms.is_empty() {
        out.push_str("\n## Terms accepted\n\n");
        for accepted in &record.terms {
            out.push_str(&format!(
                "- {} (terms {}) by {}\n",
                accepted.item, accepted.terms_version, accepted.person
            ));
        }
    }
    out.push_str(
        "\n## Next\n\n- `mandalia doctor` checks this install again.\n\
         - `mandalia setup` opens the wizard again to change an answer.\n\
         - `mandalia uninstall` removes everything setup installed and lists each credential to revoke.\n",
    );
    out
}

fn engine_proved(state: &State) -> Check {
    // What the engine check found is what is true: it is a pass only if the
    // engine ran a container, never because nothing could be tried.
    let engine = state
        .steps
        .iter()
        .filter(|record| record.id == StepId::Dependencies)
        .flat_map(|record| record.checks.iter())
        .find(|check| check.id == "engine")
        .map(|check| check.verdict);
    match engine {
        Some(Verdict::Pass) => Check::new(
            "engine",
            "Container engine",
            Verdict::Pass,
            "Proven in the dependencies step.",
        ),
        Some(Verdict::NotAvailable) => Check::new(
            "engine",
            "Container engine",
            Verdict::NotAvailable,
            "Running and new enough, but not proved: it cannot be checked until the package carries the step image.",
        ),
        Some(Verdict::Info | Verdict::Warn | Verdict::Fail) | None => {
            fail("engine", "Container engine", "Not proven yet.")
                .fix("Go back to the Dependencies page.")
        }
    }
}

fn prove(ctx: &mut Ctx<'_>) -> Vec<Check> {
    let host = ctx.host;
    let answers = ctx.state.answers.clone();
    let mut checks = Vec::new();

    let binary = host.binary_path();
    checks.push(if host.is_file(&binary) {
        Check::new(
            "files",
            "Program",
            Verdict::Pass,
            format!("{} is in place.", binary.display()),
        )
    } else {
        fail(
            "files",
            "Program",
            format!("{} is missing.", binary.display()),
        )
        .fix("Go back to the Instance page and continue from there.")
    });

    checks.push(match host.path_contains(&host.install_dir) {
        Ok(true) => Check::new("path", "PATH", Verdict::Pass, "mandalia is on your PATH."),
        Ok(false) => fail("path", "PATH", "The install folder is not on your PATH.")
            .fix("Go back to the Instance page and continue from there."),
        Err(e) => fail("path", "PATH", format!("Your PATH could not be read: {e}"))
            .fix("Sign out of the computer and in again, then run setup again."),
    });

    let config = config_path(host, &answers);
    checks.push(match host.read_text(&config) {
        Ok(text) if text.parse::<toml::Table>().is_ok() => Check::new(
            "config",
            "Configuration",
            Verdict::Pass,
            format!("{} is valid.", config.display()),
        ),
        Ok(_) => fail(
            "config",
            "Configuration",
            format!("{} is not valid.", config.display()),
        )
        .fix("Correct the file or remove it, then run setup again."),
        Err(e) => fail(
            "config",
            "Configuration",
            format!("{}: {e}", config.display()),
        )
        .fix("Go back to the Instance page and continue from there."),
    });

    // What engine was found goes in the record, now that there is a folder for it.
    if let Some(dependency) = ctx.state.dependency.clone()
        && dependency.state == EngineState::Running
    {
        let seen = EngineSeen {
            name: dependency.name,
            version: dependency.version,
        };
        if let Err(e) = update_record(host, |record| record.engine = Some(seen)) {
            checks.push(fail("record", "Record", e).fix(WRITE_FIX));
        }
    }

    checks.push(engine_proved(ctx.state));

    checks.push(Check::new(
        "smoke",
        "Smoke run",
        Verdict::NotAvailable,
        "Not run. It needs the mandalia kernel, which is not part of this version.",
    ));

    // The report describes this step too, so record the checks so far first.
    // They are saved once, with the rest, when the step is over.
    ctx.state.finish_step(StepId::Prove, checks.clone());
    let report = host.report_path();
    match host.write_if_different(&report, render_report(host, ctx.state).as_bytes()) {
        Ok(written) => {
            if written {
                ctx.log.changed(format!("Wrote {}", report.display()));
            }
            checks.push(Check::new(
                "report",
                "Report",
                Verdict::Pass,
                format!("Up to date at {}.", report.display()),
            ));
        }
        Err(e) => checks
            .push(fail("report", "Report", format!("{}: {e}", report.display())).fix(WRITE_FIX)),
    }

    let stored = SecretStore::at(host, &host.instance_dir(&answers.instance.name))
        .list()
        .len();
    let leaks = leaked_into(host, &answers);
    checks.push(if leaks.is_empty() {
        Check::new(
            "secrets",
            "Secrets",
            Verdict::Pass,
            format!(
                "{stored} stored. None appears in the config, the saved progress, the manifest, the record or the report."
            ),
        )
    } else {
        let list: Vec<String> = leaks.iter().map(|p| p.display().to_string()).collect();
        fail(
            "secrets",
            "Secrets",
            format!("A stored credential appears in {}.", list.join(", ")),
        )
        .fix("This is a fault in setup. Revoke that credential and report the fault.")
    });
    checks
}

// ---------------------------------------------------------------- plan and doctor

/// What setup would change on this machine, for `--dry-run`. Changes nothing.
pub fn plan_text(host: &Host, tables: &Tables, answers: &Answers) -> Vec<String> {
    let mut lines = Vec::new();
    let misplaced = folders::problems(host, answers);
    if !misplaced.is_empty() {
        lines.extend(
            misplaced
                .into_iter()
                .map(|problem| format!("Stop: {problem}")),
        );
        return lines;
    }
    for folder in host.missing_folders(&host.install_dir) {
        lines.push(format!("Create folder {}", folder.display()));
    }
    if !host.is_file(&host.binary_path()) {
        lines.push(format!("Copy mandalia to {}", host.binary_path().display()));
    }
    if !host.path_contains(&host.install_dir).unwrap_or(false) {
        let after = match host.path_size() {
            Ok((entries, length)) => format!(
                ", after the {entries} entries ({length} characters) already there, which stay as they are"
            ),
            Err(e) => format!(". It could not be read just now: {e}"),
        };
        lines.push(format!(
            "Add {} to your PATH{after}",
            host.install_dir.display()
        ));
    }
    let dir = host.instance_dir(&answers.instance.name);
    for folder in host.missing_folders(&dir) {
        lines.push(format!("Create folder {}", folder.display()));
    }
    for folder in host.missing_folders(&folders::projects_home(host, answers)) {
        lines.push(format!("Create folder {}", folder.display()));
    }
    lines.push(format!("Write {}", config_path(host, answers).display()));
    for repository in folders::repositories(answers) {
        lines.push(format!(
            "Note the project in {} as \"{}\". Nothing in that folder is changed",
            repository.path.display(),
            repository.id
        ));
    }
    match tables.deps.row(host.machine().system().as_str()) {
        Some(row) => {
            let report = deps::report(row, &deps::detect(host, row));
            if report.plan.is_empty() {
                lines.push(match tables.step_image {
                    Some(_) => format!("Run one test container with {} and remove it", row.name),
                    None => format!(
                        "Check {} is running. A test container cannot be run yet: there is no step image",
                        row.name
                    ),
                });
            } else if answers.dependencies.install_missing {
                lines.extend(report.plan_text);
            } else {
                lines.push(format!(
                    "Stop: {} is not running, and install_missing is false",
                    row.name
                ));
            }
        }
        None => {
            lines.push("Stop: no container engine can be installed on this platform".to_string())
        }
    }
    for kind in [OptionKind::Runtime, OptionKind::Forge] {
        for account in answers.accounts(kind) {
            lines.push(format!(
                "Test the {} credential \"{}\" with its provider and store it in {}",
                kind.as_str(),
                account.id,
                dir.join("secrets").display()
            ));
        }
    }
    lines.push(format!("Write {}", host.report_path().display()));
    lines
}
