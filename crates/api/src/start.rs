//! A safe start (spec 11 section 5, "Undo and safe start"). A start leaves a marker and
//! clears it once ready; a start that finds the marker of the same settings knows that they
//! did not reach ready, and goes back to the last ones that did. A restore of a backup asked
//! for in the app is also carried out here, before the records are opened.

use crate::auth::write_private;
use crate::settings::{self, CONFIG_FILE, Problems, effective};
use config::Config;
use domain::time::Time;
use domain::types::sha256_hex;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

const DIR: &str = "start";
const KNOWN_GOOD: &str = "known-good.toml";
const MARKER: &str = "marker";
const UNDONE: &str = "undone.json";
const RESTORE: &str = "restore.json";
pub(crate) const RESTORE_FAILED: &str = "restore-failed";

/// What the start of the program should do with the settings file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Decision {
    /// Start with the file as it is.
    Start,
    /// Put the last known good file back; these keys are undone.
    FallBack(Vec<String>),
}

/// Pure: `current` is the file, `known_good` the last one a start reached ready with, and
/// `marker` the digest of the file a start used that never became ready.
pub fn decide(
    current: &str,
    known_good: Option<&str>,
    marker: Option<&str>,
    env: &[(String, String)],
) -> Decision {
    let Some(good) = known_good else {
        return Decision::Start;
    };
    let Ok(good_read) = effective(good, env) else {
        return Decision::Start;
    };
    let keys: Vec<String> = match effective(current, env) {
        Ok(read) if marker == Some(sha256_hex(current.as_bytes()).as_str()) => {
            settings::differences(&good_read.config, &read.config)
                .into_iter()
                .map(|d| d.key)
                .collect()
        }
        Ok(_) => Vec::new(),
        Err(problems) => problems.into_iter().map(|(key, _)| key).collect(),
    };
    if keys.is_empty() {
        Decision::Start
    } else {
        Decision::FallBack(keys)
    }
}

/// What the program starts with.
#[derive(Debug)]
pub struct StartPlan {
    /// The settings to build the adapters from and to give the engine (`load_settings`).
    pub config: Config,
    /// Keys whose change was undone because the program did not become ready with it.
    pub undone: Vec<String>,
    /// The backup that was put in place of the records.
    pub restored: Option<String>,
    /// Why a restore that was asked for did not happen; the records are as they were.
    pub restore_failed: Option<String>,
}

#[derive(Debug)]
pub enum StartProblem {
    /// A file under the data root could not be read or written.
    Files(std::io::Error),
    /// The settings cannot be used and there is nothing to go back to.
    Settings(Problems),
}

impl From<std::io::Error> for StartProblem {
    fn from(e: std::io::Error) -> StartProblem {
        StartProblem::Files(e)
    }
}

impl std::fmt::Display for StartProblem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StartProblem::Files(_) => f.write_str("The data folder could not be used."),
            StartProblem::Settings(problems) => {
                f.write_str("The settings file cannot be used.")?;
                for (key, message) in problems {
                    write!(f, " {key}: {message}.")?;
                }
                Ok(())
            }
        }
    }
}

impl std::error::Error for StartProblem {}

#[derive(Serialize, Deserialize)]
struct Undone {
    keys: Vec<String>,
}

#[derive(Serialize, Deserialize)]
struct Restore {
    name: String,
}

fn dir(root: &Path) -> PathBuf {
    root.join(DIR)
}

fn remove(path: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        Ok(()) | Err(_) => Ok(()),
    }
}

fn optional(path: &Path) -> std::io::Result<Option<String>> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// Asks for a backup to replace the records at the next start.
pub(crate) fn request_restore(root: &Path, name: &str) -> std::io::Result<()> {
    std::fs::create_dir_all(dir(root))?;
    let request = Restore {
        name: name.to_string(),
    };
    write_private(&dir(root).join(RESTORE), &serde_json::to_vec(&request)?)
}

/// Moves the records aside, puts the backup in their place, and puts them back when that
/// does not work. Nothing is deleted.
fn replace_records(root: &Path, name: &str, at: Time) -> std::io::Result<Option<String>> {
    let layout = store::Layout::new(root);
    let aside = layout
        .db_dir
        .join(format!("before-restore-{}", at.millis()));
    std::fs::create_dir_all(&aside)?;
    let mut moved = Vec::new();
    match move_aside(&layout.db_file, &aside, &mut moved) {
        Ok(()) => match store::restore(&layout.backups, name, root) {
            Ok(_) => Ok(None),
            Err(e) => {
                put_back(moved)?;
                Ok(Some(e.plain()))
            }
        },
        // Never left half moved: an empty set of records must not be opened.
        Err(e) => {
            put_back(moved)?;
            Err(e)
        }
    }
}

/// The database and its two side files, each noted in `moved` as it goes.
fn move_aside(
    db_file: &Path,
    aside: &Path,
    moved: &mut Vec<(PathBuf, PathBuf)>,
) -> std::io::Result<()> {
    for suffix in ["", "-wal", "-shm"] {
        let mut from = db_file.as_os_str().to_os_string();
        from.push(suffix);
        let from = PathBuf::from(from);
        if let Some(file) = from.file_name()
            && from.exists()
        {
            let to = aside.join(file);
            std::fs::rename(&from, &to)?;
            moved.push((from, to));
        }
    }
    Ok(())
}

fn put_back(moved: Vec<(PathBuf, PathBuf)>) -> std::io::Result<()> {
    for (from, to) in moved {
        std::fs::rename(to, from)?;
    }
    Ok(())
}

fn carry_out_restore(root: &Path, at: Time, plan: &mut StartPlan) -> std::io::Result<()> {
    let path = dir(root).join(RESTORE);
    let Some(text) = optional(&path)? else {
        return Ok(());
    };
    // Removed first: a restore that stops the program is not tried again and again.
    remove(&path)?;
    let Ok(request) = serde_json::from_str::<Restore>(&text) else {
        return Ok(());
    };
    match replace_records(root, &request.name, at)? {
        None => {
            remove(&dir(root).join(RESTORE_FAILED))?;
            plan.restored = Some(request.name);
        }
        Some(why) => {
            write_private(&dir(root).join(RESTORE_FAILED), why.as_bytes())?;
            plan.restore_failed = Some(why);
        }
    }
    Ok(())
}

/// The one function the program's start calls, before it opens the records: carries out a
/// restore that was asked for, goes back to the last good settings when the newest ones did
/// not reach ready, and leaves the marker. Call `Running::ready` once ready.
pub fn prepare_start(
    root: &Path,
    env: &[(String, String)],
    at: Time,
) -> Result<StartPlan, StartProblem> {
    std::fs::create_dir_all(dir(root))?;
    let mut plan = StartPlan {
        config: Config::defaults(),
        undone: Vec::new(),
        restored: None,
        restore_failed: None,
    };
    carry_out_restore(root, at, &mut plan)?;
    let file = root.join(CONFIG_FILE);
    let mut text = settings::read_file(&file)?;
    let good = optional(&dir(root).join(KNOWN_GOOD))?;
    let marker = optional(&dir(root).join(MARKER))?;
    if let (Decision::FallBack(keys), Some(good)) =
        (decide(&text, good.as_deref(), marker.as_deref(), env), good)
    {
        // What is replaced is kept, owner only, even when it cannot be read: it may hold
        // hours of the person's own edits.
        write_private(&dir(root).join("undone.toml"), text.as_bytes())?;
        let record = Undone { keys: keys.clone() };
        write_private(
            &dir(root).join(UNDONE),
            &serde_json::to_vec(&record).map_err(std::io::Error::other)?,
        )?;
        write_private(&file, good.as_bytes())?;
        plan.undone = keys;
        text = good;
    }
    plan.config = effective(&text, env)
        .map_err(StartProblem::Settings)?
        .config;
    write_private(
        &dir(root).join(MARKER),
        sha256_hex(text.as_bytes()).as_bytes(),
    )?;
    Ok(plan)
}

/// The start reached ready with this text: it is the one to go back to from now on.
pub(crate) fn reached_ready(root: &Path, started_text: &str) -> std::io::Result<()> {
    std::fs::create_dir_all(dir(root))?;
    write_private(&dir(root).join(KNOWN_GOOD), started_text.as_bytes())?;
    remove(&dir(root).join(MARKER))
}

/// The keys that were undone and that the person has not saved over since.
pub fn undone(root: &Path) -> Vec<String> {
    std::fs::read(dir(root).join(UNDONE))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Undone>(&bytes).ok())
        .map_or_else(Vec::new, |u| u.keys)
}

pub(crate) fn forget_undone(root: &Path) -> std::io::Result<()> {
    remove(&dir(root).join(UNDONE))
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOD: &str = "[limits]\nmax_parallel = 3\n";
    const NEW: &str = "[limits]\nmax_parallel = 5\n";
    const BROKEN: &str = "[limits]\nmax_parallel = 0\n";

    fn digest(text: &str) -> String {
        sha256_hex(text.as_bytes())
    }

    #[test]
    fn safe_start_decides_every_case() {
        let back = Decision::FallBack(vec!["limits.max_parallel".to_string()]);
        let other = digest("something else");
        for current in [NEW, BROKEN] {
            for good in [None, Some(current), Some(GOOD)] {
                for marker in [None, Some(digest(current)), Some(other.clone())] {
                    let got = decide(current, good, marker.as_deref(), &[]);
                    let tried_and_failed = marker == Some(digest(current));
                    // Back only when there is another sound text, and the newest one cannot
                    // be read or was already tried without reaching ready.
                    let expected = if good == Some(GOOD) && (current == BROKEN || tried_and_failed)
                    {
                        back.clone()
                    } else {
                        Decision::Start
                    };
                    assert_eq!(got, expected, "{current:?} {good:?} {marker:?}");
                }
            }
        }
    }

    #[test]
    fn safe_start_does_not_go_back_to_an_unsound_text_or_for_a_comment() {
        let marker = digest(BROKEN);
        assert_eq!(
            decide(NEW, Some(BROKEN), Some(&marker), &[]),
            Decision::Start
        );
        let commented = format!("# mine\n{GOOD}");
        let marker = digest(&commented);
        assert_eq!(
            decide(&commented, Some(GOOD), Some(&marker), &[]),
            Decision::Start
        );
    }

    #[test]
    fn safe_start_goes_back_names_the_key_and_does_not_loop() {
        let root = std::env::temp_dir().join(format!("api-start-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let file = root.join(CONFIG_FILE);
        std::fs::write(&file, GOOD).unwrap();
        let first = prepare_start(&root, &[], Time::EPOCH).unwrap();
        assert!(first.undone.is_empty());
        reached_ready(&root, GOOD).unwrap();

        // A change, a start that does not reach ready, and the next start.
        std::fs::write(&file, NEW).unwrap();
        assert_eq!(
            prepare_start(&root, &[], Time::EPOCH)
                .unwrap()
                .config
                .limits
                .max_parallel,
            5
        );
        let again = prepare_start(&root, &[], Time::EPOCH).unwrap();
        assert_eq!(again.config.limits.max_parallel, 3);
        assert_eq!(again.undone, ["limits.max_parallel"]);
        assert_eq!(undone(&root), ["limits.max_parallel"]);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), GOOD);
        // Even if the good one does not reach ready either, nothing more is undone.
        let third = prepare_start(&root, &[], Time::EPOCH).unwrap();
        assert!(third.undone.is_empty());
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn safe_start_keeps_a_copy_of_what_it_replaces_even_when_it_cannot_be_read() {
        let root = std::env::temp_dir().join(format!("api-start-c-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        reached_ready(&root, GOOD).unwrap();
        let mine = format!("# my notes\n{BROKEN}");
        std::fs::write(root.join(CONFIG_FILE), &mine).unwrap();
        prepare_start(&root, &[], Time::EPOCH).unwrap();
        let kept = std::fs::read_to_string(root.join("start/undone.toml"));
        assert_eq!(kept.unwrap_or_default(), mine);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn safe_start_refuses_a_broken_file_with_nothing_to_go_back_to() {
        let root = std::env::temp_dir().join(format!("api-start-b-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join(CONFIG_FILE), BROKEN).unwrap();
        let error = prepare_start(&root, &[], Time::EPOCH).unwrap_err();
        assert!(error.to_string().contains("limits.max_parallel"), "{error}");
        std::fs::remove_dir_all(&root).unwrap();
    }
}
