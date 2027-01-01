//! Whose fault a failed check is. Changes made by hand reach main unchecked; a ticket standing on
//! them is not blamed, and one ticket is filed to repair the product.
use crate::git::{self, must};
use crate::manifest::{self, Manifest};
use crate::steps::{Done, Ran, own, path};
use crate::{Engine, run::tail};
use anyhow::Result;
use chrono::Utc;
use domain::ladder::{MAINS_FAULT, REPAIRS_MAIN};
use domain::{results::Criterion, *};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use store::{Attempt, Product, Ticket, tickets::NewTicket, work::End};
use tokio::fs;

/// First sentence of a check that was not held against its ticket. It is looked for later.
const EXCUSED: &str = "The product itself fails this check, so this is not held against the ticket.";
/// Starts the line that keeps the failed check's name with what it said.
const NAMED: char = '\u{1}';

/// One failed check, as `check.mjs` writes it.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct Failure {
    pub name: String,
    pub output: String,
}

/// What is known about repairing the version the ticket stands on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Repair {
    Never,
    /// This ticket is repairing the product now, for whichever version.
    Open(i64),
    /// Main has moved on to a version that passes.
    Made,
    /// One was asked for this version and is closed: dropped by the person.
    Given,
}

#[derive(Debug, PartialEq, Eq)]
enum Fault {
    Tickets,
    File,
    Wait(i64),
    /// Already repaired: only check again, on the newer version.
    Again,
}

/// `failed` is the check the ticket failed, `main` those that fail without its work.
fn fault(failed: &str, main: &[String], is_repair: bool, repair: Repair) -> Fault {
    // "asked" is what the ticket itself wants. The repair stands on the broken version and would
    // wait for itself.
    if failed == "asked" || is_repair || !main.iter().any(|n| n == failed) {
        return Fault::Tickets;
    }
    match repair {
        Repair::Never => Fault::File,
        Repair::Open(id) => Fault::Wait(id),
        Repair::Made => Fault::Again,
        Repair::Given => Fault::Tickets,
    }
}

/// A failed result as it is kept, with the check's name.
pub(crate) fn kept(failed: Option<&str>, detail: &str) -> String {
    failed.map_or_else(|| detail.to_owned(), |name| format!("{NAMED}{name}\n{detail}"))
}

pub(crate) fn kept_apart(detail: &str) -> (Option<&str>, &str) {
    detail.strip_prefix(NAMED).and_then(|d| d.split_once('\n')).map_or((None, detail), |(name, rest)| (Some(name), rest))
}

/// Whether the last check before attempt `now` that came to an end was not held against the ticket.
pub(crate) fn was_excused(past: &[Attempt], now: i64) -> bool {
    let last = past.iter().rev().find(|x| x.id < now && x.kind == StepKind::Check && x.outcome.is_some_and(|o| o != Outcome::Environment));
    last.and_then(|x| x.detail.as_deref()).is_some_and(|d| d.starts_with(EXCUSED))
}

/// A check's name in words.
fn plain(name: &str) -> &str {
    match name {
        "install" => "package installation",
        "start" => "startup",
        other => other.strip_prefix("check:").unwrap_or(other),
    }
}

/// What the repair has to achieve.
fn criterion(m: &Manifest, name: &str) -> Criterion {
    match m.checks.iter().find(|c| name.strip_prefix("check:") == Some(c.name.as_str())) {
        Some(c) => Criterion { kind: CriterionKind::Command, text: format!("The check \"{}\" passes again.", c.name), run: Some(c.run.clone()) },
        None => Criterion { kind: CriterionKind::Screen, text: "The product installs and starts again.".into(), run: None },
    }
}

fn done(outcome: Outcome, detail: String) -> Done {
    Done { outcome, end: End { detail: Some(detail), ..End::default() }, pictures: None }
}

impl Engine {
    /// What the last run of `check.mjs` in this attempt found wrong.
    pub(crate) async fn failures(&self, a: &Attempt) -> Vec<Failure> {
        let text = fs::read_to_string(self.run_dir(a.id).join("out/failures.json")).await.unwrap_or_default();
        serde_json::from_str(&text).unwrap_or_default()
    }

    /// Some when the check the ticket failed also fails without its work. The ticket then waits.
    pub(crate) async fn blame_main(&self, a: &Attempt, t: &Ticket, p: &Product, head: &str, failed: &str, said: &str) -> Result<Option<Done>> {
        // What a library has is the product's to clean up, also when main holds it already.
        if failed == "asked" || failed.starts_with("drift:") {
            return Ok(None);
        }
        let repo = self.repo(p.home());
        let base = must(&repo, &["merge-base", "main", head]).await?;
        let Some(main) = self.main_failures(a, p, &base).await else { return Ok(None) };
        let names: Vec<String> = main.iter().map(|f| f.name.clone()).collect();
        if !names.iter().any(|n| n == failed) {
            return Ok(None);
        }

        let _turn = self.turn(p.id).await;
        // The person may have stopped the ticket while main was being checked.
        if self.store.attempt(a.id).await?.state != AttemptState::Running {
            return Ok(None);
        }
        let now = must(&repo, &["rev-parse", "main"]).await?;
        let repair = if now != base && self.store.passed_before(&must(&repo, &["rev-parse", &format!("{now}^{{tree}}")]).await?).await? {
            Repair::Made
        } else if let Some(id) = self.store.open_repair(p.id).await? {
            Repair::Open(id)
        } else if self.store.repair_filed(p.id, &base).await? {
            Repair::Given
        } else {
            Repair::Never
        };
        let wait_for = match fault(failed, &names, t.labels.iter().any(|l| l == REPAIRS_MAIN), repair) {
            Fault::Tickets => return Ok(None),
            Fault::Again => None,
            Fault::Wait(id) => Some(id),
            Fault::File => Some(self.file_repair(p, &base, failed, &main).await?),
        };
        // Linked and put back before the attempt ends, so that it is not started again in between.
        if let Some(repair) = wait_for {
            self.store.link(t.id, repair, LinkKind::DependsOn, "mandalia").await?;
        }
        self.store.set_status(t.id, Status::Todo, None, "mandalia").await?;
        Ok(Some(done(MAINS_FAULT, format!("{EXCUSED}\n{}", tail(said, 4000)))))
    }

    /// For a repair that changed nothing, perhaps because the person mended the product by hand:
    /// closes it when main passes. None when main still fails.
    pub(crate) async fn repaired_already(&self, a: &Attempt, t: &Ticket, p: &Product, main: &str) -> Result<Option<Done>> {
        match self.main_failures(a, p, main).await {
            None => Ok(Some(Done::trouble("It could not be checked whether the product still needs the repair."))),
            Some(f) if !f.is_empty() => Ok(None),
            Some(_) => {
                if self.store.attempt(a.id).await?.state == AttemptState::Running {
                    self.store.set_status(t.id, Status::Done, Some(Resolution::Done), "mandalia").await?;
                    self.store.close_epics().await?;
                }
                Ok(Some(done(Outcome::Stopped, "The product passes its checks again, so there is nothing left to repair.".into())))
            }
        }
    }

    pub(crate) async fn file_repair(&self, p: &Product, base: &str, failed: &str, main: &[Failure]) -> Result<i64> {
        let repo = self.repo(p.home());
        let log = must(&repo, &["log", "--first-parent", "-n", "30", "--format=%h%x09%T%x09%s", base]).await?;
        let mut changes = String::new();
        for line in log.lines() {
            let mut parts = line.splitn(3, '\t');
            let (Some(short), Some(tree), Some(subject)) = (parts.next(), parts.next(), parts.next()) else { continue };
            // The log gives whole tree names, as the results are kept under.
            if self.store.passed_before(tree).await? {
                break;
            }
            changes.push_str(&format!("- {subject} ({short})\n"));
        }
        let output = main.iter().find(|f| f.name == failed).map_or("", |f| f.output.as_str());
        let others: Vec<&str> = main.iter().filter(|f| f.name != failed).map(|f| plain(&f.name)).collect();
        let also = if others.is_empty() { String::new() } else { format!("\nAlso failing: {}.\n", others.join(", ")) };
        let body = format!(
            "The check \"{}\" fails on the product as it is, without the work of any ticket.\n{also}\nWhat it said:\n\n```\n{}\n```\n\nChanges since the last version that passed:\n\n{changes}",
            plain(failed),
            tail(output, 3000)
        );
        let m = self.manifest(p, base).await?;
        let id = self
            .store
            .add_ticket(
                &NewTicket {
                    product: p.key.clone(),
                    title: format!("Fix the {} check after manual changes", plain(failed)),
                    body: Some(body),
                    kind: Some(TicketType::Bug),
                    priority: Some(Priority::Highest),
                    status: Some(Status::Todo),
                    labels: Some(vec![REPAIRS_MAIN.into()]),
                    criteria: Some(vec![criterion(&m, failed)]),
                    ..NewTicket::default()
                },
                "mandalia",
            )
            .await?;
        let key = self.store.ticket(id).await?.key;
        self.store.note(Some(p.id), Some(id), "mandalia", "product.main_fails", json!({ "commit": base, "ticket": key })).await?;
        self.tell("state", Some(p.id), Some(id));
        Ok(id)
    }

    /// The product's own checks that fail on a version of main; none when it passed before.
    /// None at all when that cannot be told.
    async fn main_failures(&self, a: &Attempt, p: &Product, commit: &str) -> Option<Vec<Failure>> {
        match self.run_main(a, p, commit).await {
            Ok(found) => found,
            Err(why) => {
                eprintln!("attempt {}: main could not be checked: {why:#}", a.id);
                None
            }
        }
    }

    async fn run_main(&self, a: &Attempt, p: &Product, commit: &str) -> Result<Option<Vec<Failure>>> {
        let repo = self.repo(p.home());
        let tree = must(&repo, &["rev-parse", &format!("{commit}^{{tree}}")]).await?;
        if self.store.passed_before(&tree).await? {
            return Ok(Some(vec![]));
        }
        let m = manifest::read(&must(&repo, &["show", &format!("{commit}:mandalia.json")]).await?)?;
        let plan = json!({
            "all": true,
            "checks": m.checks.iter().map(|c| json!({ "name": c.name, "run": c.run })).collect::<Vec<_>>(),
            "install": m.install,
            "tests": [],
            "commands": [],
            "health": { "command": m.run.command, "path": m.run.health, "port": manifest::PORT },
        })
        .to_string();
        let image = self.image_of(&m.tools);
        let used = self.used_versions(&m.uses).await?;
        let config: String = Sha256::digest(format!("main{plan}{image}{used}")).iter().map(|b| format!("{b:02x}")).collect();
        if let Some((false, detail)) = self.store.check_result(&tree, &config).await? {
            return Ok(Some(serde_json::from_str(&detail)?));
        }

        let name = self.step_name(a.id);
        self.docker.remove(&name).await;
        // Following starts the log afresh; what the ticket's own checks said stays in front.
        let mut log = fs::read(self.log_path(a.id)).await.unwrap_or_default();
        self.folders(a).await?;
        // Not under `trees/`: the running product may be mounted from there.
        let dir = self.run_dir(a.id).join("main");
        must(&self.config.data, &["clone", "-q", "--no-hardlinks", "--no-checkout", path(&repo)?, path(&dir)?]).await?;
        git::git(&dir, &["checkout", "-q", "--detach", commit]).await?;
        own(&dir).await?;
        self.put(a, "checks.json", &plan).await?;
        if self.made(&m.tools, Some(a)).await.is_err() {
            return Ok(None);
        }
        let since = Utc::now();
        let mut found = vec![];
        self.let_fetch(a.id, p, commit).await?;
        for phase in ["install", "check"] {
            self.docker.remove(&name).await;
            let mut s = self.step_spec(a, &format!("runs/{}/main", a.id), false, vec!["node".into(), "/opt/mandalia/check.mjs".into(), phase.into()]);
            self.equip(&mut s, &m.tools, Some(a)).await?;
            if phase == "install" {
                self.join_relay(&mut s).await?;
            } else if self.start_beside(a, &mut s, &m.uses).await?.is_some() {
                return Ok(None);
            }
            self.starting_one(self.docker.start(&s)).await?;
            let ran = self.follow_from(since, a, &name, |l| l.strip_prefix("::").map(|l| format!("Without this ticket: {l}"))).await?;
            log.extend(fs::read(self.log_path(a.id)).await.unwrap_or_default());
            fs::write(self.log_path(a.id), &log).await?;
            match ran {
                Ran::Exit(0) => {}
                Ran::Exit(1) => {
                    found = self.failures(a).await;
                    if found.is_empty() {
                        return Ok(None);
                    }
                    break;
                }
                // Out of time or memory, or the registry: nothing is known.
                Ran::Exit(_) | Ran::NoMemory | Ran::TooLong(_) => return Ok(None),
            }
        }
        let detail = if found.is_empty() { String::new() } else { serde_json::to_string(&found)? };
        // Never a failed install, as in `check_commit`: main would stay broken for good after one bad fetch.
        if found.iter().all(|f| f.name != "install") {
            self.store.save_check(&tree, &config, found.is_empty(), &detail).await?;
        }
        Ok(Some(found))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(n: &[&str]) -> Vec<String> {
        n.iter().map(|n| (*n).to_owned()).collect()
    }

    #[test]
    fn a_fault_that_was_there_before_is_not_the_tickets() {
        let main = names(&["check:lint", "check:tests", "start"]);
        for failed in ["check:tests", "start"] {
            assert_eq!(fault(failed, &main, false, Repair::Never), Fault::File);
        }
        for failed in ["check:types", "install", "asked"] {
            assert_eq!(fault(failed, &main, false, Repair::Never), Fault::Tickets);
        }
        assert_eq!(fault("check:tests", &[], false, Repair::Never), Fault::Tickets);
        let said = kept(Some("check:tests"), "tests failed:\nwhy");
        assert_eq!(kept_apart(&said), (Some("check:tests"), "tests failed:\nwhy"));
        assert_eq!(kept_apart("kept before names were"), (None, "kept before names were"));
    }

    #[test]
    fn the_repair_is_never_excused() {
        let main = names(&["check:tests"]);
        for repair in [Repair::Never, Repair::Open(7), Repair::Made, Repair::Given] {
            assert_eq!(fault("check:tests", &main, true, repair), Fault::Tickets);
        }
    }

    #[test]
    fn one_broken_version_gets_one_repair() {
        let main = names(&["check:tests"]);
        let judged = |repair| fault("check:tests", &main, false, repair);
        assert_eq!(judged(Repair::Never), Fault::File);
        assert_eq!(judged(Repair::Open(7)), Fault::Wait(7));
        // Dropped by the person: not asked again, and the failure counts.
        assert_eq!(judged(Repair::Given), Fault::Tickets);
        assert_eq!(judged(Repair::Made), Fault::Again);
    }
}
