//! Backups, and the doctor.

use crate::dispatch::{Answer, App, Call};
use crate::doctor::{self, Facts};
use crate::error::ApiError;
use crate::handlers::{newest_first, page};
use crate::types::*;
use crate::views::time;
use crate::{auth, start};
use engine::PhaseOutcome;
use setup::model::{Check, Verdict};
use std::collections::BTreeSet;
use std::time::Duration;
use store::BackupInfo;

/// The names of the backups that were restored into a scratch folder and matched.
const VERIFIED: &str = "backups-verified.json";
const SCRATCH: &str = "scratch-verify";

fn verified(app: &App) -> BTreeSet<String> {
    std::fs::read(app.config.root.join(VERIFIED))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn shown(info: &BackupInfo, proven: &BTreeSet<String>) -> BackupView {
    BackupView {
        id: info.name.clone(),
        at: time(info.made),
        size_bytes: info.bytes,
        kind: if info.label == "manual" {
            "manual"
        } else {
            "automatic"
        }
        .to_string(),
        verified: proven.contains(&info.name),
    }
}

/// Restores into a scratch folder, compares, and takes the folder away again. The records in
/// use are not held while this runs.
fn prove(app: &App, name: &str) -> Result<(), ApiError> {
    let scratch = app.config.root.join(SCRATCH);
    let remove = || match std::fs::remove_dir_all(&scratch) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(ApiError::server(
            "The folder for trying a backup could not be cleared.",
        )),
        Ok(()) | Err(_) => Ok(()),
    };
    remove()?;
    let found = store::verify_backup(
        &store::Layout::new(&app.config.root).backups,
        name,
        &scratch,
    );
    remove()?;
    found?;
    let mut all = verified(app);
    all.insert(name.to_string());
    let unsaved = || ApiError::server("The result of the check could not be kept.");
    let bytes = serde_json::to_vec(&all).map_err(|_| unsaved())?;
    auth::write_private(&app.config.root.join(VERIFIED), &bytes).map_err(|_| unsaved())
}

pub(crate) fn backups(app: &App, call: &mut Call) -> Result<Answer, ApiError> {
    let proven = verified(app);
    let items = app
        .engine
        .read_store(|s| s.backups())?
        .iter()
        .map(|b| (newest_first(b.number), shown(b, &proven)))
        .collect();
    page(call, items)
}

pub(crate) fn back_up(app: &App, call: &mut Call) -> Result<Answer, ApiError> {
    let _held = app.files();
    let keep = app.settings.live().running.config.backup.keep;
    let now = app.now();
    let info = app.engine.read_store(|s| s.backup("manual", now))?;
    prove(app, &info.name)?;
    let keep = usize::try_from(keep).unwrap_or(usize::MAX);
    app.engine.read_store(|s| s.prune_backups(keep))?;
    call.concerns("backup", &info.name);
    Answer::json(&shown(&info, &verified(app)))
}

/// The records cannot be replaced while they are open: the backup is proven now and put in
/// place at the next start (`prepare_start`).
pub(crate) fn restore(app: &App, call: &mut Call) -> Result<Answer, ApiError> {
    let id = call.param("id").to_string();
    let _held = app.files();
    // Only a name that is in the list, so that nothing outside the folder can be named.
    let listed = app.engine.read_store(|s| s.backups())?;
    if !listed.iter().any(|b| b.name == id) {
        return Err(ApiError::not_found("There is no such backup."));
    }
    prove(app, &id)?;
    call.concerns("backup", &id);
    start::request_restore(&app.config.root, &id)
        .map_err(|_| ApiError::server("The restore could not be arranged."))?;
    Answer::json(&BackupRestore {
        restart_needed: true,
    })
}

fn facts(app: &App) -> Facts<'_> {
    Facts {
        engine: &app.engine,
        root: &app.config.root,
        env: &app.config.env,
        engine_digest: &app.config.engine_digest,
        web_dir: &app.config.web_dir,
        vault: &app.vault,
        now: app.now(),
    }
}

fn shown_check(c: Check) -> DoctorCheck {
    DoctorCheck {
        id: c.id,
        label: c.title,
        state: match c.verdict {
            Verdict::Pass | Verdict::Info => "ok",
            Verdict::Warn | Verdict::NotAvailable => "warn",
            Verdict::Fail => "fail",
        }
        .to_string(),
        message: c.detail,
        repair: Some(c.fix)
            .filter(|f| !f.is_empty())
            .map(|effect| Repair { effect }),
    }
}

pub fn checks(app: &App) -> Vec<DoctorCheck> {
    doctor::run(&facts(app))
        .into_iter()
        .map(shown_check)
        .collect()
}

pub(crate) fn doctor_report(app: &App, _: &mut Call) -> Result<Answer, ApiError> {
    Answer::json(&DoctorReport {
        checked_at: time(app.now()),
        checks: checks(app),
    })
}

/// What the last regular check did. A part that took longer than the time between two checks
/// is slow.
pub(crate) fn heartbeat(app: &App, _: &mut Call) -> Result<Answer, ApiError> {
    let tick_seconds = app.engine.read(|s| s.policy().limits.tick_seconds);
    let tick_seconds = u64::from(tick_seconds);
    let last = app.engine.last_tick();
    let phases = last.iter().flat_map(|report| {
        report.phases.iter().map(|part| TickPhase {
            name: sentence_case(part.phase.plain()),
            last_ms: u64::try_from(part.took.as_millis()).unwrap_or(u64::MAX),
            state: part_state(&part.outcome, part.took, tick_seconds).to_string(),
            last_at: time(report.at),
        })
    });
    let phases = phases.collect();
    Answer::json(&Heartbeat {
        last_tick_at: last.as_ref().map(|report| time(report.at)),
        tick_seconds,
        phases,
    })
}

fn part_state(outcome: &PhaseOutcome, took: Duration, tick_seconds: u64) -> &'static str {
    match outcome {
        PhaseOutcome::Failed(_) => "failed",
        PhaseOutcome::Ok if took.as_secs() >= tick_seconds => "slow",
        PhaseOutcome::Ok => "ok",
    }
}

fn sentence_case(words: &str) -> String {
    let mut rest = words.chars();
    rest.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(rest).collect()
    })
}

pub fn repair(app: &App, call: &mut Call) -> Result<Answer, ApiError> {
    let id = call.param("id").to_string();
    let _held = app.files();
    let check = doctor::repair(&facts(app), &id)
        .ok_or_else(|| ApiError::not_found("There is nothing to repair by that name."))?
        .map_err(ApiError::server)?;
    call.concerns("check", &id);
    app.wake();
    Answer::json(&shown_check(check))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_part_that_takes_the_time_between_two_checks_is_slow() {
        let ok = PhaseOutcome::Ok;
        assert_eq!(part_state(&ok, Duration::from_millis(4999), 5), "ok");
        assert_eq!(part_state(&ok, Duration::from_secs(5), 5), "slow");
        let failed = PhaseOutcome::Failed(String::new());
        assert_eq!(part_state(&failed, Duration::ZERO, 5), "failed");
    }
}
