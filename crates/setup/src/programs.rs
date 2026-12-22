//! The programs the AI accounts need (ADR 0013), as setup knows them: which ones the answers
//! ask for, what the manifest and the record keep of one, and doctor's look at the copy on
//! disk. Fetching is not done here: one function in the product does that.

use crate::host::{Host, sha256_hex};
use crate::manifest::{Entry, Manifest};
use crate::model::{Answers, Check, Verdict};
use crate::record::terms_version;
use crate::steps::{Tables, fail, update_record};
use providers::{PROGRAMS_FOLDER, Program, platform_here};
use std::path::PathBuf;

/// A program the answers' accounts need.
#[derive(Debug)]
pub struct Needed<'a> {
    pub program: &'a Program,
    /// An account that needs it has `accept_terms`: only then may it be installed.
    pub accepted: bool,
}

/// Each program once, in the order the accounts name them.
pub fn needed<'a>(tables: &'a Tables, answers: &Answers) -> Vec<Needed<'a>> {
    let mut found: Vec<Needed<'a>> = Vec::new();
    for account in &answers.runtime_account {
        let program = tables
            .catalogue
            .find(&account.option)
            .and_then(|option| tables.catalogue.adapter(&option.adapter))
            .and_then(|adapter| adapter.program.as_ref());
        let Some(program) = program else {
            continue;
        };
        match found.iter_mut().find(|n| n.program.name == program.name) {
            Some(known) => known.accepted |= account.accept_terms,
            None => found.push(Needed {
                program,
                accepted: account.accept_terms,
            }),
        }
    }
    found
}

/// Records that the person agreed to the program's terms, and lists its folder in the
/// manifest, before it is fetched.
pub fn record(host: &Host, instance: &str, program: &Program) -> Result<(), String> {
    let (person, at) = (host.machine().identity().user, host.machine().now());
    update_record(host, |record| {
        let version = terms_version(&program.terms_link);
        record.accept(&program.terms_item(), &version, &person, at);
    })?;
    let folder = host
        .instance_dir(instance)
        .join(PROGRAMS_FOLDER)
        .join(&program.name);
    let mut manifest = Manifest::load(host)?;
    let entry = Entry::Program {
        name: program.name.clone(),
        path: folder.display().to_string(),
    };
    manifest.record(host, entry).map_err(|e| e.to_string())
}

/// The file of this computer's copy, below the instance folder.
fn file_of(host: &Host, instance: &str, program: &Program) -> Option<PathBuf> {
    let row = program.platforms.iter().find(|p| p.id == platform_here())?;
    let folder = host.instance_dir(instance).join(program.folder());
    Some(folder.join(Program::file_name(&row.url)))
}

/// Doctor's line about one program of one instance.
pub(crate) fn check(host: &Host, instance: &str, program: &Program, wanted: bool) -> Option<Check> {
    let title = format!("{} {} in \"{instance}\"", program.name, program.version);
    let file = file_of(host, instance, program).filter(|f| host.is_file(f));
    let Some(file) = file else {
        if !wanted {
            return None;
        }
        return Some(match program.checked_copy(platform_here()) {
            Ok(_) => Check::new("program", &title, Verdict::Warn, "Not installed.")
                .fix("Install it on the page for AI accounts."),
            Err(why) => Check::new("program", &title, Verdict::Warn, why),
        });
    };
    let right = program.checked_copy(platform_here()).is_ok_and(|copy| {
        std::fs::read(&file).is_ok_and(|bytes| sha256_hex(&bytes).eq_ignore_ascii_case(copy.sha256))
    });
    Some(if right {
        Check::new(
            "program",
            &title,
            Verdict::Pass,
            "Installed, and it is the file this release names.",
        )
    } else {
        fail(
            "program",
            &title,
            "The file is not the one this release names.",
        )
        .fix("Install it again on the page for AI accounts.")
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::AccountAnswers;
    use providers::Platform;

    const BODY: &[u8] = b"a stand-in program";

    fn row(sum: Option<String>) -> Program {
        Program {
            name: "stand-in".to_string(),
            version: "1.0.0".to_string(),
            terms_link: "https://example.invalid/terms".to_string(),
            checked: "2026-12-22".to_string(),
            platforms: vec![Platform {
                id: platform_here().to_string(),
                url: "https://example.invalid/program".to_string(),
                size: Some(BODY.len() as u64),
                sha256: sum,
            }],
        }
    }

    #[test]
    fn doctor_reports_the_copy_and_uninstall_takes_it_even_when_data_stays() {
        let dir = std::env::temp_dir().join(format!("setup-programs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("programs").join("mandalia")).unwrap();
        let host = Host::sandbox(&dir);
        let program = row(Some(sha256_hex(BODY)));
        let missing = check(&host, "home", &program, true).unwrap();
        assert_eq!(missing.detail, "Not installed.");
        assert!(check(&host, "home", &program, false).is_none());
        let unnamed = check(&host, "home", &row(None), true).unwrap();
        assert!(unnamed.detail.contains("does not name a checked copy"));

        let instance = host.instance_dir("home");
        std::fs::create_dir_all(instance.join(program.folder())).unwrap();
        std::fs::write(instance.join("instance.json"), "{}").unwrap();
        let file = file_of(&host, "home", &program).unwrap();
        std::fs::write(&file, BODY).unwrap();
        let mut manifest = Manifest::default();
        manifest
            .record(
                &host,
                Entry::Instance {
                    name: "home".to_string(),
                    path: instance.display().to_string(),
                },
            )
            .unwrap();
        record(&host, "home", &program).unwrap();
        let listed = Manifest::load(&host).unwrap().entries;
        assert!(listed.iter().any(|e| e.describe().contains("stand-in")));
        let installed = check(&host, "home", &program, true).unwrap();
        assert_eq!(installed.verdict, Verdict::Pass);
        std::fs::write(&file, b"something else").unwrap();
        assert_eq!(
            check(&host, "home", &program, true).unwrap().verdict,
            Verdict::Fail
        );

        let plan = crate::uninstall::plan(&host, None).unwrap();
        assert!(
            plan.remove.iter().any(|l| l.contains("stand-in")),
            "{plan:?}"
        );
        crate::uninstall::run(&host, None, &crate::model::Log::new(false)).unwrap();
        assert!(instance.join("instance.json").is_file());
        assert!(!instance.join("programs").join("stand-in").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_program_is_wanted_once_and_installed_only_when_an_account_accepts() {
        let tables = Tables::load().unwrap();
        let account = |id: &str, accept_terms| AccountAnswers {
            id: id.to_string(),
            option: "claude-code.api_key".to_string(),
            accept_terms,
            secret: "env:KEY".to_string(),
        };
        let mut answers = Answers {
            runtime_account: vec![account("a", false)],
            ..Answers::default()
        };
        assert!(!needed(&tables, &answers)[0].accepted);
        answers.runtime_account.push(account("b", true));
        let found = needed(&tables, &answers);
        assert_eq!(found.len(), 1);
        assert!(found[0].accepted);
    }

    #[test]
    fn uninstall_names_what_the_engine_installed_and_leaves_a_folder_that_is_not_ours() {
        let dir = std::env::temp_dir().join(format!("setup-programs-own-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("programs").join("mandalia")).unwrap();
        let host = Host::sandbox(&dir);
        let instance = host.instance_dir("home");
        let held = instance.join(PROGRAMS_FOLDER).join("stand-in");
        let listed = Entry::Instance {
            name: "home".to_string(),
            path: instance.display().to_string(),
        };
        // No marker: the folder is not one setup made, so nothing in it is touched.
        std::fs::create_dir_all(&held).unwrap();
        let mut manifest = Manifest::default();
        manifest.record(&host, listed.clone()).unwrap();
        let quiet = crate::model::Log::new(false);
        let plan = crate::uninstall::plan(&host, None).unwrap();
        assert!(
            plan.remove.iter().all(|l| !l.contains("programs in")),
            "{plan:?}"
        );
        crate::uninstall::run(&host, None, &quiet).unwrap();
        assert!(held.is_dir());
        // With the marker, what the engine installed (never in the manifest) is named first.
        std::fs::write(instance.join("instance.json"), "{}").unwrap();
        let mut manifest = Manifest::default();
        manifest.record(&host, listed).unwrap();
        let plan = crate::uninstall::plan(&host, None).unwrap();
        assert!(
            plan.remove.iter().any(|l| l.contains("programs in")),
            "{plan:?}"
        );
        crate::uninstall::run(&host, None, &quiet).unwrap();
        assert!(!instance.join(PROGRAMS_FOLDER).exists());
        assert!(instance.join("instance.json").is_file());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// The entry is written before the download, which may fail or wait: doctor's look at the
    /// copy speaks of that, the manifest comparison does not.
    #[test]
    fn a_program_that_never_arrived_does_not_turn_the_manifest_red() {
        let dir = std::env::temp_dir().join(format!("setup-programs-doc-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("programs").join("mandalia")).unwrap();
        let host = Host::sandbox(&dir);
        record(&host, "home", &row(None)).unwrap();
        let tables = Tables::load().unwrap();
        let checks = crate::doctor::doctor(&host, &tables, false, &crate::model::Log::new(false));
        let manifest = checks.iter().find(|c| c.id == "manifest").unwrap();
        assert_eq!(manifest.verdict, Verdict::Pass, "{manifest:?}");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
