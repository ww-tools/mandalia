//! `mandalia doctor`: the same checks as setup, at any time, and with `--fix`
//! only the fixes that change nothing a person chose.

use crate::deps;
use crate::host::{Host, name_collisions};
use crate::manifest::{Entry, Manifest};
use crate::model::{Answers, Check, Log, State, Verdict};
use crate::probe::run_probe;
use crate::programs;
use crate::secrets::{SecretMeta, SecretStore};
use crate::settings::{self, Standing};
use crate::steps::{Tables, fail, outcome_check, update_record};
use std::collections::BTreeSet;
use std::path::Path;

/// What one `--fix` did, in words.
type Fixed = Vec<String>;

fn pass(id: &str, title: &str, detail: impl Into<String>) -> Check {
    Check::new(id, title, Verdict::Pass, detail)
}

fn name_check(host: &Host) -> Check {
    let collisions = name_collisions(host, &host.machine().path_dirs(), &host.install_dir);
    if collisions.is_empty() {
        return pass(
            "name",
            "Another program named mandalia",
            "None on your PATH.",
        );
    }
    let list: Vec<String> = collisions.iter().map(|p| p.display().to_string()).collect();
    fail(
        "name",
        "Another program named mandalia",
        format!("Found {}.", list.join(", ")),
    )
    .fix("Remove or rename it, or take its folder off your PATH.")
}

fn is_present(host: &Host, entry: &Entry) -> bool {
    match entry {
        Entry::Folder { path } | Entry::ProjectsFolder { path } | Entry::Instance { path, .. } => {
            host.is_dir(Path::new(path))
        }
        Entry::File { path } => host.is_file(Path::new(path)),
        Entry::PathEntry { dir } => host.path_contains(Path::new(dir)).unwrap_or(false),
        // A program is listed before it is downloaded; `program_checks` says how the copy is.
        Entry::ResumeAtLogin { .. }
        | Entry::Dependency { .. }
        | Entry::OsFeature { .. }
        | Entry::Program { .. } => true,
    }
}

/// With `--fix`, a PATH entry that went missing is put back. Nothing else in
/// the manifest is something doctor can make again without a person's say.
fn put_back_path_entries(host: &Host, manifest: &Manifest, log: &Log) -> Fixed {
    let mut done = Vec::new();
    for entry in &manifest.entries {
        if let Entry::PathEntry { dir } = entry
            && !is_present(host, entry)
            && matches!(host.path_add(Path::new(dir)), Ok(true))
        {
            log.changed(format!("Added {dir} to your PATH again"));
            done.push(format!("put {dir} back on your PATH"));
        }
    }
    done
}

fn manifest_check(host: &Host, manifest: &Manifest, fixed: &Fixed) -> Check {
    let missing: Vec<String> = manifest
        .entries
        .iter()
        .filter(|entry| !is_present(host, entry))
        .map(Entry::describe)
        .collect();
    let again = if fixed.is_empty() {
        String::new()
    } else {
        format!(" Fixed: {}.", fixed.join("; "))
    };
    if missing.is_empty() {
        pass(
            "manifest",
            "Install manifest",
            format!(
                "All {} recorded items are present.{again}",
                manifest.entries.len()
            ),
        )
    } else {
        fail(
            "manifest",
            "Install manifest",
            format!("Missing: {}.{again}", missing.join("; ")),
        )
        .fix("Run setup again to put them back.")
    }
}

fn engine_check(host: &Host, tables: &Tables) -> Check {
    let title = "Container engine";
    let Some(row) = tables.deps.row(host.machine().system().as_str()) else {
        return fail("engine", title, "Not supported on this platform.");
    };
    match deps::detect(host, row).server_version {
        Some(version) if deps::version_at_least(&version, &row.min_engine_version) => pass(
            "engine",
            title,
            format!("{} {version} is running.", row.name),
        ),
        Some(version) => fail(
            "engine",
            title,
            format!(
                "{} runs engine {version}; {} or newer is needed.",
                row.name, row.min_engine_version
            ),
        )
        .fix("Update it."),
        None => fail("engine", title, format!("{} is not running.", row.name)).fix("Start it."),
    }
}

fn project_checks(host: &Host, config: &config::Config) -> Vec<Check> {
    config
        .project
        .iter()
        .map(|project| {
            let (title, id) = (
                format!("Project \"{}\"", project.id),
                format!("project-{}", project.id),
            );
            if host.is_dir(Path::new(&project.path)) {
                pass(&id, &title, format!("{} is there.", project.path))
            } else {
                Check::new(
                    &id,
                    &title,
                    Verdict::Warn,
                    format!("{} is no longer there.", project.path),
                )
                .fix("If you moved it, run setup and point to where it is now.")
            }
        })
        .collect()
}

fn credential_checks(host: &Host, tables: &Tables, dir: &Path) -> Vec<Check> {
    let store = SecretStore::at(host, dir);
    let listed = store.list();
    let mut checks = missing_keys(host, dir, &listed);
    for meta in listed {
        let id = format!("credential-{}", meta.name);
        let title = format!("Credential {}", meta.name);
        let Some(option) = tables.catalogue.find(&meta.option) else {
            checks.push(Check::new(
                &id,
                &title,
                Verdict::Warn,
                "This version no longer knows how to test it.",
            ));
            continue;
        };
        checks.push(match store.read(&meta.name) {
            Ok(value) => {
                let outcome = run_probe(&option.probe, &value);
                let at = host.machine().now();
                let _ = update_record(host, |record| {
                    record.note_probe(&meta.name, outcome.clone(), at);
                });
                outcome_check(&id, &title, &outcome)
            }
            Err(e) => fail(
                &id,
                &title,
                format!("Its value cannot be read: {}", e.kind()),
            )
            .fix("Run setup and enter it again."),
        });
    }
    checks
}

/// The keys the settings name in the store that are not in it.
fn missing_keys(host: &Host, dir: &Path, listed: &[SecretMeta]) -> Vec<Check> {
    let Ok(text) = host.read_text(&dir.join("config.toml")) else {
        return Vec::new();
    };
    let config = config::parse(&text).config;
    let runtimes = config.runtime_account.iter().map(|a| &a.api_key);
    let named: BTreeSet<&str> = runtimes
        .chain(config.forge.iter().map(|f| &f.token))
        .flatten()
        .filter_map(|reference| reference.strip_prefix("secret:"))
        .collect();
    named
        .into_iter()
        .filter(|name| listed.iter().all(|meta| meta.name != *name))
        .map(|name| {
            fail(
                &format!("credential-{name}"),
                &format!("Credential {name}"),
                "The settings name this key and it is not stored.",
            )
            .fix("Run setup and enter it.")
        })
        .collect()
}

fn keys(list: &[String]) -> String {
    list.join(", ")
}

/// The settings file against what the answers render: the fingerprint of each,
/// and every key that differs. A key the person changed by hand is theirs and is
/// only named; a key the answers changed that setup has not applied yet is what
/// `--fix` applies, through the same path setup uses.
fn settings_checks(
    host: &Host,
    tables: &Tables,
    answers: &Answers,
    fix: bool,
    log: &Log,
) -> Vec<Check> {
    let title = format!("Settings of \"{}\"", answers.instance.name);
    let standing = match settings::compare(host, answers, tables) {
        Ok(standing) => standing,
        Err(e) => return vec![fail("settings", &title, e)],
    };
    let needs_writing = match &standing {
        Standing::Missing => true,
        Standing::Invalid(_) => false,
        Standing::Read { pending, .. } => !pending.is_empty(),
    };
    let mut note = String::new();
    let standing = if fix && needs_writing {
        match settings::write_settings(host, answers, tables, log) {
            Ok(_) => {
                note = " Fixed: the settings were written again from the answers.".to_string();
                settings::compare(host, answers, tables).unwrap_or(standing)
            }
            Err(e) => return vec![fail("settings", &title, e)],
        }
    } else {
        standing
    };
    vec![match standing {
        Standing::Missing => fail("settings", &title, "config.toml is missing.")
            .fix("Run doctor --fix, or run setup again."),
        Standing::Invalid(why) => fail(
            "settings",
            &title,
            format!("config.toml is not valid: {why}."),
        )
        .fix("Correct the file, or remove it and run doctor --fix."),
        Standing::Read {
            file,
            answers,
            by_hand,
            pending,
        } => {
            let mut detail = format!("Fingerprint {file}.");
            if file == answers && by_hand.is_empty() && pending.is_empty() {
                detail.push_str(" It is what the answers give.");
                pass("settings", &title, format!("{detail}{note}"))
            } else {
                if file != answers {
                    detail.push_str(&format!(" The answers give {answers}."));
                }
                if !by_hand.is_empty() {
                    detail.push_str(&format!(" Changed by hand: {}.", keys(&by_hand)));
                }
                if !pending.is_empty() {
                    detail.push_str(&format!(" Not yet applied: {}.", keys(&pending)));
                }
                let check =
                    Check::new("settings", &title, Verdict::Warn, format!("{detail}{note}"));
                if pending.is_empty() {
                    check
                } else {
                    check.fix("Run doctor --fix, or run setup again.")
                }
            }
        }
    }]
}

fn instance_checks(host: &Host, tables: &Tables, name: &str, fix: bool, log: &Log) -> Vec<Check> {
    let dir = host.instance_dir(name);
    let saved = State::load(host).ok().flatten();
    let mut checks = match saved.filter(|s| s.answers.instance.name == name) {
        Some(state) => settings_checks(host, tables, &state.answers, fix, log),
        None => vec![Check::new(
            "settings",
            &format!("Settings of \"{name}\""),
            Verdict::Info,
            "There are no saved answers to compare the settings with.",
        )],
    };
    if let Ok(text) = host.read_text(&dir.join("config.toml")) {
        checks.extend(project_checks(host, &config::parse(&text).config));
    }
    checks.extend(credential_checks(host, tables, &dir));
    checks.extend(program_checks(host, tables, name));
    checks
}

/// The programs that are installed, or that an account of the saved answers needs.
fn program_checks(host: &Host, tables: &Tables, name: &str) -> Vec<Check> {
    let saved = State::load(host).ok().flatten();
    let answers = saved.filter(|s| s.answers.instance.name == name);
    let wanted = answers.map(|s| programs::needed(tables, &s.answers));
    let wanted = wanted.unwrap_or_default();
    let adapters = tables.catalogue.adapters.iter();
    adapters
        .filter_map(|adapter| adapter.program.as_ref())
        .filter_map(|program| {
            let asked = wanted.iter().any(|n| n.program.name == program.name);
            programs::check(host, name, program, asked)
        })
        .collect()
}

/// Checks an existing install: the program, the PATH, the engine, the settings,
/// every credential, and the manifest against what is really on the machine.
/// With `fix`, only what changes nothing a person chose.
pub fn doctor(host: &Host, tables: &Tables, fix: bool, log: &Log) -> Vec<Check> {
    let manifest_path = host.manifest_path();
    if !host.is_file(&manifest_path) {
        return vec![
            fail(
                "installed",
                "Install",
                format!(
                    "mandalia is not installed here: {} does not exist.",
                    manifest_path.display()
                ),
            )
            .fix("Run setup."),
        ];
    }
    let manifest = match Manifest::load(host) {
        Ok(manifest) => manifest,
        Err(e) => {
            return vec![fail(
                "manifest",
                "Install manifest",
                format!("Cannot be read: {e}"),
            )];
        }
    };
    let fixed = if fix {
        put_back_path_entries(host, &manifest, log)
    } else {
        Vec::new()
    };
    let mut checks = vec![
        name_check(host),
        manifest_check(host, &manifest, &fixed),
        engine_check(host, tables),
    ];
    for entry in &manifest.entries {
        if let Entry::Instance { name, .. } = entry {
            checks.extend(instance_checks(host, tables, name, fix, log));
        }
    }
    checks.push(Check::new(
        "kernel",
        "Kernel",
        Verdict::NotAvailable,
        "The mandalia kernel is not part of this version.",
    ));
    checks
}
