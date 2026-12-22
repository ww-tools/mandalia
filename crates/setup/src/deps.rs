//! The one host dependency: a container engine. Detect it, plan how to get
//! it, carry the plan out, and prove it works by doing what the kernel will.
//! What the machine has comes from the machine; this file decides.

use crate::host::{DECLINED, Host, RESUME_NAME, sha256_hex};
use crate::manifest::{Entry, Manifest};
use crate::model::{Action, DepReport, EngineState, Log};
use serde::Deserialize;

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct EngineRow {
    pub platform: String,
    pub id: String,
    pub name: String,
    /// When every value in this row was last checked against the vendor.
    pub checked: String,
    pub source: String,
    /// Each value that could not be confirmed, with the reason.
    pub unverified: Vec<String>,
    /// The oldest engine the kernel can run on (sub-path mounts of a volume).
    pub min_engine_version: String,
    pub client: String,
    pub client_paths: Vec<String>,
    pub app_paths: Vec<String>,
    pub licence_url: String,
    pub licence_note: String,
    pub licence_must_accept: bool,
    pub needs_admin: bool,
    pub may_need_restart: bool,
    /// What to tell the person when software cannot do the install.
    pub instructions: String,
    pub package_manager: String,
    pub package_check: Vec<String>,
    pub package_id: String,
    /// The version asked for, or the one expected when the manager cannot pin.
    pub package_version: String,
    pub package_pins: bool,
    pub package_install: Vec<String>,
    pub installer_url: String,
    pub installer_version: String,
    pub installer_sha256: String,
    pub installer_file: String,
    pub installer_signer: String,
    pub installer_args: Vec<String>,
    pub os_feature_id: String,
    pub os_feature_name: String,
    pub os_feature_check: Vec<String>,
    pub os_feature_install: Vec<String>,
    /// What to do after install: `start`, `add_user_to_group:<name>`.
    pub after: Vec<String>,
    pub start_wait_seconds: u64,
    pub probe_volume: String,
    pub probe_command: Vec<String>,
    pub probe_expect: String,
}

impl EngineRow {
    /// True when every value of the row was confirmed.
    pub fn verified(&self) -> bool {
        self.unverified.is_empty()
    }

    /// True when a verified installer can be downloaded: an address and the
    /// SHA-256 to check it against.
    pub(crate) fn can_download(&self) -> bool {
        !self.installer_url.is_empty() && !self.installer_sha256.is_empty()
    }

    fn starts_after_install(&self) -> bool {
        self.after.iter().any(|step| step == "start")
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DependencyTable {
    pub checked: String,
    pub source: String,
    pub network_url: String,
    pub min_memory_mb: u64,
    pub want_memory_mb: u64,
    pub min_disk_mb: u64,
    pub want_disk_mb: u64,
    pub engine: Vec<EngineRow>,
}

impl DependencyTable {
    pub fn load() -> Result<DependencyTable, String> {
        DependencyTable::from_toml(include_str!("../data/dependencies.toml"))
    }

    pub fn from_toml(text: &str) -> Result<DependencyTable, String> {
        toml::from_str(text).map_err(|e| format!("dependency table: {e}"))
    }

    pub fn row(&self, platform: &str) -> Option<&EngineRow> {
        self.engine.iter().find(|row| row.platform == platform)
    }
}

/// What was found on the machine. Planning from these is pure.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Facts {
    /// How to call the engine's client, if it is installed.
    pub client: Option<String>,
    pub server_version: Option<String>,
    pub app_path: Option<String>,
    pub os_feature_ok: bool,
    pub package_manager_ok: bool,
}

pub(crate) fn detect(host: &Host, row: &EngineRow) -> Facts {
    host.machine().engine_facts(row)
}

fn numbers(version: &str) -> Vec<u64> {
    version
        .split('.')
        .map(|part| {
            part.chars()
                .take_while(char::is_ascii_digit)
                .collect::<String>()
                .parse()
                .unwrap_or(0)
        })
        .collect()
}

/// True when `found` is `min` or newer. Compares the numbers of each part, so
/// 26.0.0 is older than 26.1 and 9 is older than 26.
pub(crate) fn version_at_least(found: &str, min: &str) -> bool {
    let (mut a, mut b) = (numbers(found), numbers(min));
    let len = a.len().max(b.len());
    a.resize(len, 0);
    b.resize(len, 0);
    a >= b
}

/// The next things to do to get from these facts to a running engine.
pub fn plan(row: &EngineRow, facts: &Facts) -> (EngineState, Vec<Action>) {
    let start = Action::StartEngine {
        name: row.name.clone(),
        wait_seconds: row.start_wait_seconds,
    };
    if let Some(version) = &facts.server_version {
        if version_at_least(version, &row.min_engine_version) {
            return (EngineState::Running, Vec::new());
        }
        return (
            EngineState::TooOld,
            vec![Action::Instructions {
                text: format!(
                    "{} runs engine {version}, and the kernel needs {} or newer. Update {}, then check again.",
                    row.name, row.min_engine_version, row.name
                ),
            }],
        );
    }
    if facts.client.is_some() || facts.app_path.is_some() {
        return (EngineState::Stopped, vec![start]);
    }
    if !facts.os_feature_ok && !row.os_feature_install.is_empty() {
        return (
            EngineState::Missing,
            vec![
                Action::EnableOsFeature {
                    id: row.os_feature_id.clone(),
                    name: row.os_feature_name.clone(),
                    command: row.os_feature_install.clone(),
                },
                Action::Restart {
                    why: format!(
                        "{} is ready only after a restart. Setup continues by itself when you sign in again.",
                        row.os_feature_name
                    ),
                },
            ],
        );
    }
    let mut actions = Vec::new();
    if facts.package_manager_ok && !row.package_install.is_empty() {
        actions.push(Action::PackageInstall {
            id: row.id.clone(),
            name: row.name.clone(),
            command: row.package_install.clone(),
        });
    } else if row.can_download() {
        actions.push(Action::Download {
            url: row.installer_url.clone(),
            file_name: row.installer_file.clone(),
            sha256: row.installer_sha256.clone(),
            signer: row.installer_signer.clone(),
        });
        actions.push(Action::RunInstaller {
            id: row.id.clone(),
            name: row.name.clone(),
            file_name: row.installer_file.clone(),
            args: row.installer_args.clone(),
        });
    } else {
        actions.push(Action::Instructions {
            text: row.instructions.clone(),
        });
        return (EngineState::Missing, actions);
    }
    if row.starts_after_install() {
        actions.push(start);
    }
    (EngineState::Missing, actions)
}

pub fn report(row: &EngineRow, facts: &Facts) -> DepReport {
    let (state, plan) = plan(row, facts);
    DepReport {
        engine_id: row.id.clone(),
        name: row.name.clone(),
        state,
        version: facts.server_version.clone().unwrap_or_default(),
        plan_text: plan.iter().map(Action::describe).collect(),
        needs_terms: row.licence_must_accept
            && plan.iter().any(|action| match action {
                Action::PackageInstall { .. } | Action::RunInstaller { .. } => true,
                Action::EnableOsFeature { .. }
                | Action::Download { .. }
                | Action::StartEngine { .. }
                | Action::Restart { .. }
                | Action::Instructions { .. } => false,
            }),
        plan,
        licence_url: row.licence_url.clone(),
        licence_note: row.licence_note.clone(),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Executed {
    Done,
    RestartNeeded,
}

fn check_exit(what: &str, code: i32) -> Result<Executed, String> {
    match code {
        0 => Ok(Executed::Done),
        // The usual "installed, restart to finish" code from Windows installers.
        3010 => Ok(Executed::RestartNeeded),
        DECLINED => Err(format!(
            "You declined the administrator prompt, so {what} was not done. Nothing was changed."
        )),
        other => Err(format!("{what} ended with exit code {other}.")),
    }
}

fn elevated(host: &Host, command: &[String], log: &Log) -> Result<i32, String> {
    let (program, args) = command.split_first().ok_or("the command is empty")?;
    host.machine().elevated(program, args, log)
}

/// True when carrying the plan out ends in a restart.
pub(crate) fn restarts(plan: &[Action]) -> bool {
    plan.iter()
        .any(|action| matches!(action, Action::Restart { .. }))
}

/// Carries out one plan. Each change is written to the manifest before it is made.
///
/// Where a restart will follow, the start at the next sign-in is registered
/// first: a run stopped after the change and before the restart still comes back.
pub(crate) fn execute(
    host: &Host,
    row: &EngineRow,
    plan: &[Action],
    manifest: &mut Manifest,
    log: &Log,
) -> Result<Executed, String> {
    if host.sandbox {
        return Err(
            "This is a test root, so setup does not install or start anything on the machine."
                .to_string(),
        );
    }
    if !restarts(plan) {
        return carry_out(host, row, plan, manifest, log);
    }
    let entry = Entry::ResumeAtLogin {
        name: RESUME_NAME.to_string(),
    };
    manifest.record(host, entry).map_err(|e| e.to_string())?;
    host.resume_register().map_err(|e| e.to_string())?;
    let done = carry_out(host, row, plan, manifest, log);
    match &done {
        Ok(Executed::RestartNeeded) => log.changed("Registered one start at your next sign-in"),
        // No restart is coming after all.
        Ok(Executed::Done) | Err(_) => host.resume_clear().map_err(|e| e.to_string())?,
    }
    done
}

fn carry_out(
    host: &Host,
    row: &EngineRow,
    plan: &[Action],
    manifest: &mut Manifest,
    log: &Log,
) -> Result<Executed, String> {
    let machine = host.machine();
    let temp = machine.temp_dir();
    let record = |manifest: &mut Manifest, entry: Entry| {
        manifest.record(host, entry).map_err(|e| e.to_string())
    };
    for action in plan {
        log.line(action.describe());
        let step = match action {
            Action::EnableOsFeature { id, name, command } => {
                record(manifest, Entry::OsFeature { id: id.clone() })?;
                log.changed(format!("Turned on {name}"));
                check_exit(&format!("turning on {name}"), elevated(host, command, log)?)?
            }
            Action::PackageInstall { id, name, command } => {
                let how = row.package_manager.clone();
                record(
                    manifest,
                    Entry::Dependency {
                        id: id.clone(),
                        how,
                    },
                )?;
                log.changed(format!("Installed {name}"));
                let code = machine.package_install(command, log)?;
                check_exit(&format!("installing {name}"), code)?
            }
            Action::Download {
                url,
                file_name,
                sha256,
                signer,
            } => {
                host.make_dirs(&temp).map_err(|e| e.to_string())?;
                let file = temp.join(file_name);
                machine.fetch(url, &file, log)?;
                let discard = || {
                    let _ = machine.remove_tree(&temp);
                };
                let bytes = machine.read(&file).map_err(|e| e.to_string())?;
                if !sha256_hex(&bytes).eq_ignore_ascii_case(sha256) {
                    discard();
                    return Err("The downloaded file is not the one this version of setup expects (its SHA-256 differs). It was deleted and nothing was installed.".to_string());
                }
                match machine.verify_signer(&file, signer) {
                    Ok(subject) => log.line(format!("Signature is valid: {subject}")),
                    Err(e) => {
                        discard();
                        return Err(format!(
                            "{e}. The file was deleted and nothing was installed."
                        ));
                    }
                }
                Executed::Done
            }
            Action::RunInstaller {
                id,
                name,
                file_name,
                args,
            } => {
                let how = "the vendor's installer".to_string();
                record(
                    manifest,
                    Entry::Dependency {
                        id: id.clone(),
                        how,
                    },
                )?;
                log.changed(format!("Installed {name}"));
                let file = temp.join(file_name);
                let code = machine.elevated(&file.to_string_lossy(), args, log);
                let _ = machine.remove_tree(&temp);
                check_exit(&format!("installing {name}"), code?)?
            }
            Action::StartEngine { name, wait_seconds } => {
                machine.engine_start(row, *wait_seconds, log)?;
                log.changed(format!("Started {name}"));
                Executed::Done
            }
            Action::Restart { .. } => Executed::RestartNeeded,
            Action::Instructions { text } => {
                return Err(format!("Setup cannot do this one for you. {text}"));
            }
        };
        if step == Executed::RestartNeeded {
            return Ok(Executed::RestartNeeded);
        }
    }
    Ok(Executed::Done)
}

/// What proving the engine came to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Proof {
    Passed,
    /// There is no image to run yet, so nothing was tried. Never a pass.
    CannotCheckYet,
    Failed(String),
}

/// Proves the engine by doing what the kernel will do: start a container from
/// the image given by id, mount a volume, reach the network from inside it.
/// Leaves nothing behind. It never pulls an image by tag.
pub fn verify(
    host: &Host,
    row: &EngineRow,
    client: &str,
    image_id: Option<&str>,
    log: &Log,
) -> Proof {
    match image_id {
        None => Proof::CannotCheckYet,
        Some(id) => match host.machine().engine_prove(row, client, id, log) {
            Ok(()) => Proof::Passed,
            Err(e) => Proof::Failed(e),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row_of(platform: &str) -> EngineRow {
        DependencyTable::load()
            .unwrap()
            .row(platform)
            .cloned()
            .unwrap()
    }

    fn windows_row() -> EngineRow {
        row_of("windows")
    }

    /// The Windows row as if its installer had been verified.
    fn downloadable_row() -> EngineRow {
        let mut row = windows_row();
        row.installer_url = "https://example.test/installer.exe".to_string();
        row.installer_sha256 = "ab".repeat(32);
        row
    }

    fn kinds(plan: &[Action]) -> Vec<&'static str> {
        plan.iter()
            .map(|action| match action {
                Action::EnableOsFeature { .. } => "os_feature",
                Action::PackageInstall { .. } => "package",
                Action::Download { .. } => "download",
                Action::RunInstaller { .. } => "installer",
                Action::StartEngine { .. } => "start",
                Action::Restart { .. } => "restart",
                Action::Instructions { .. } => "instructions",
            })
            .collect()
    }

    fn running(version: &str) -> Facts {
        Facts {
            client: Some("docker".to_string()),
            server_version: Some(version.to_string()),
            os_feature_ok: true,
            ..Facts::default()
        }
    }

    #[test]
    fn every_platform_has_a_checked_row_that_says_what_it_could_not_confirm() {
        let table = DependencyTable::load().unwrap();
        assert!(table.network_url.starts_with("https://"));
        for platform in ["windows", "macos", "linux"] {
            let row = table.row(platform).unwrap();
            assert_eq!(row.checked, "2026-12-21", "{platform}");
            assert!(row.source.starts_with("https://"), "{platform}");
            assert!(row.licence_url.starts_with("https://"), "{platform}");
            assert!(!row.probe_command.is_empty(), "{platform}");
            assert!(!row.instructions.is_empty(), "{platform}");
            assert!(
                row.unverified.iter().all(|reason| reason.len() > 20),
                "{platform}"
            );
            // An installer is never offered without the hash to check it by.
            if !row.installer_url.is_empty() {
                assert!(!row.installer_sha256.is_empty(), "{platform}");
                assert!(!row.installer_version.is_empty(), "{platform}");
                assert!(!row.installer_signer.is_empty(), "{platform}");
            }
            // A package manager row names the version it asks for, in the
            // command itself where the manager can pin.
            if !row.package_install.is_empty() {
                assert!(!row.package_version.is_empty(), "{platform}");
                assert_eq!(
                    row.package_pins,
                    row.package_install.contains(&row.package_version),
                    "{platform}"
                );
            }
        }
    }

    #[test]
    fn the_kernel_needs_an_engine_with_sub_path_mounts_so_every_row_asks_for_26() {
        let table = DependencyTable::load().unwrap();
        for row in &table.engine {
            assert!(
                version_at_least(&row.min_engine_version, "26.0.0"),
                "{}",
                row.platform
            );
            assert!(!version_at_least("25.9.9", &row.min_engine_version));
        }
    }

    #[test]
    fn versions_compare_by_number_not_by_text() {
        assert!(version_at_least("26.0.0", "26.0.0"));
        assert!(version_at_least("29.10.2", "26.0.0"));
        assert!(version_at_least("26.1", "26.0.9"));
        assert!(!version_at_least("9.0.0", "26.0.0"));
        assert!(!version_at_least("25.0.5-rc1", "26.0.0"));
        assert!(version_at_least("27.0.0-rc.1", "26.0.0"));
        assert!(!version_at_least("", "26.0.0"));
    }

    #[test]
    fn a_running_engine_needs_nothing() {
        let (state, plan) = plan(&windows_row(), &running("29.10.2"));
        assert_eq!(state, EngineState::Running);
        assert!(plan.is_empty());
    }

    #[test]
    fn a_running_engine_that_is_too_old_is_not_accepted_and_is_not_reinstalled() {
        let (state, plan) = plan(&windows_row(), &running("25.0.3"));
        assert_eq!(state, EngineState::TooOld);
        assert_eq!(kinds(&plan), vec!["instructions"]);
    }

    #[test]
    fn a_stopped_engine_is_started_not_reinstalled() {
        let facts = Facts {
            client: Some("docker".to_string()),
            os_feature_ok: true,
            ..Facts::default()
        };
        let (state, plan) = plan(&windows_row(), &facts);
        assert_eq!(state, EngineState::Stopped);
        assert_eq!(kinds(&plan), vec!["start"]);
        assert!(!report(&windows_row(), &facts).needs_terms);
    }

    #[test]
    fn a_fresh_machine_gets_the_os_feature_first_and_then_a_restart() {
        let (state, plan) = plan(&windows_row(), &Facts::default());
        assert_eq!(state, EngineState::Missing);
        assert_eq!(kinds(&plan), vec!["os_feature", "restart"]);
    }

    #[test]
    fn with_a_package_manager_the_engine_comes_from_it_at_the_version_asked_for() {
        let facts = Facts {
            os_feature_ok: true,
            package_manager_ok: true,
            ..Facts::default()
        };
        let row = windows_row();
        let (_, plan) = plan(&row, &facts);
        assert_eq!(kinds(&plan), vec!["package", "start"]);
        assert!(report(&row, &facts).plan_text[0].contains("--version 4.103.0"));
        assert!(report(&row, &facts).needs_terms);
    }

    #[test]
    fn without_a_package_manager_a_verified_installer_is_downloaded_checked_by_hash_and_signer() {
        let facts = Facts {
            os_feature_ok: true,
            ..Facts::default()
        };
        let row = downloadable_row();
        let report = report(&row, &facts);
        assert_eq!(kinds(&report.plan), vec!["download", "installer", "start"]);
        assert!(report.needs_terms);
        assert!(report.plan_text[0].contains(&row.installer_signer));
        assert!(report.plan_text[0].contains(&row.installer_sha256));
        assert!(report.plan_text[1].contains("administrator"));
    }

    #[test]
    fn an_installer_without_a_hash_is_never_offered_only_instructions() {
        let facts = Facts {
            os_feature_ok: true,
            ..Facts::default()
        };
        let (state, plan) = plan(&windows_row(), &facts);
        assert_eq!(state, EngineState::Missing);
        assert_eq!(kinds(&plan), vec!["instructions"]);
    }

    #[test]
    fn a_test_root_never_installs() {
        let row = windows_row();
        let host = Host::sandbox(std::path::Path::new("nowhere"));
        let (_, plan) = plan(&row, &Facts::default());
        let mut manifest = Manifest::default();
        let result = execute(&host, &row, &plan, &mut manifest, &Log::default());
        assert!(result.is_err());
        assert!(manifest.entries.is_empty());
    }

    #[test]
    fn with_no_image_to_run_the_engine_is_never_reported_as_proven() {
        let host = Host::sandbox(std::path::Path::new("nowhere"));
        let proof = verify(&host, &windows_row(), "docker", None, &Log::default());
        assert_eq!(proof, Proof::CannotCheckYet);
    }
}
