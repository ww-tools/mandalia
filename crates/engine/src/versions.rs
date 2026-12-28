//! Every product's versions: tickets are planned into them, and a finished one is written into the
//! product, tagged and described. mandalia's own releases go their own way (`release/auto.mjs`).
use crate::Engine;
use crate::git::{self, must};
use crate::products::is_own_way;
use crate::steps::Done;
use anyhow::Result;
use chrono::{TimeDelta, Utc};
use domain::versions::{self, Number, To};
use domain::*;
use std::path::Path;
use std::sync::Arc;
use store::versions::Planned;
use store::work::Start;
use store::{Attempt, Product, Release};

mod files;

/// The message of the commit that carries a number. A tag on such a commit is mandalia's.
fn message(number: Number) -> String {
    format!("Version {number}")
}

fn tag(number: Number) -> String {
    format!("refs/tags/v{number}")
}

/// The finished version the board's tickets are waiting for.
struct Due {
    id: i64,
    number: Number,
    /// What is new in it, a line a ticket.
    notes: String,
    tickets: Vec<Planned>,
    /// The numbers of the versions before.
    before: Vec<String>,
}

fn due(releases: &[Release], planned: &[Planned]) -> Option<Due> {
    let rules: Vec<_> = releases.iter().map(Release::rules).collect();
    let id = versions::due(&rules, &planned.iter().map(Planned::item).collect::<Vec<_>>())?;
    let number = rules.iter().find(|r| r.id == id)?.number?;
    let tickets: Vec<Planned> = planned.iter().filter(|t| t.release_id == Some(id) && t.done).cloned().collect();
    let notes = tickets.iter().map(|t| t.says.split_whitespace().collect::<Vec<_>>().join(" ")).collect::<Vec<_>>().join("\n");
    let before = rules.iter().filter(|r| r.released_at.is_some()).filter_map(|r| r.number).map(|n| n.to_string()).collect();
    Some(Due { id, number, notes, tickets, before })
}

/// Whether all this work is part of `commit`.
async fn holds(repo: &Path, commit: &str, tickets: &[Planned]) -> Result<bool> {
    for merged in tickets.iter().filter_map(|t| t.merged_commit.as_deref()) {
        if !git::is_ancestor(repo, merged, commit).await? {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Where the tag of a version from before mandalia wrote numbers belongs: on the commit of its last
/// finished ticket. An error says why it cannot be placed.
async fn place_of(repo: &Path, due: &Due) -> Result<Result<String, &'static str>> {
    let Some(commit) = due.tickets.iter().filter(|t| t.merged_commit.is_some()).max_by_key(|t| t.closed_at).and_then(|t| t.merged_commit.clone()) else {
        return Ok(Err("none of its tickets changed the product"));
    };
    if !git::is_ancestor(repo, &commit, "main").await? {
        return Ok(Err("the work of its last ticket is not in the product's history"));
    }
    if git::rev(repo, &format!("{}^{{commit}}", tag(due.number))).await?.is_some_and(|there| there != commit) {
        return Ok(Err("a tag with its number is already somewhere else"));
    }
    Ok(Ok(commit))
}

/// The commit that writes `number` into the product on top of `main`. `main` itself when every file
/// says it already, or none can.
async fn written(repo: &Path, main: &str, shares: Option<&str>, number: Number, before: &[String]) -> Result<String> {
    let mut found = vec![];
    let mut modes = std::collections::HashMap::new();
    for line in must(repo, &["ls-tree", "-r", "-z", main]).await?.split('\0') {
        let Some((head, file)) = line.split_once('\t') else { continue };
        let mode = head.split(' ').next().unwrap_or("");
        // Not a link: what it points to is looked at where it stands.
        if mode.starts_with("100") && files::own(file, shares) {
            // Whole, with the line at its end.
            let o = git::git(repo, &["cat-file", "blob", &format!("{main}:{file}")]).await?;
            anyhow::ensure!(o.ok, "{file}: {}", o.stderr);
            modes.insert(file.to_owned(), mode.to_owned());
            found.push((file.to_owned(), o.stdout));
        }
    }
    let changed = files::write(&found, &number.to_string(), before);
    if changed.is_empty() {
        return Ok(main.to_owned());
    }
    let changed: Vec<(String, String, String)> = changed.into_iter().map(|(file, text)| (modes[&file].clone(), file, text)).collect();
    let tree = git::with_files(repo, main, &changed).await?;
    must(repo, &["commit-tree", &tree, "-p", main, "-m", &message(number)]).await
}

impl Engine {
    /// Plans new tickets into versions and finishes what is ready, one product after another.
    pub(crate) async fn keep_versions(self: &Arc<Self>) -> Result<()> {
        if self.store.settings().await?.paused {
            return Ok(());
        }
        for c in self.store.products().await?.into_iter().filter(|c| c.product.main_commit.is_some()) {
            self.phase(&format!("the version of {}", c.product.name), self.keep_version(&c.product)).await;
        }
        Ok(())
    }

    async fn keep_version(self: &Arc<Self>, p: &Product) -> Result<()> {
        let repo = self.repo(&p.slug);
        if is_own_way(&repo).await? {
            return Ok(());
        }
        let since = self.store.versions_from(p.id).await?;
        let rules: Vec<_> = self.store.releases(p.id).await?.iter().map(Release::rules).collect();
        let items: Vec<_> = self.store.planned(p.id).await?.iter().map(Planned::item).collect();
        let moves = versions::place(&rules, &items, since.timestamp_micros());
        for (ticket, to) in &moves {
            let release = match to {
                To::Version(id) => *id,
                To::New(number) => self.store.made_release(p.id, *number).await?,
            };
            self.store.plan_into(*ticket, release).await?;
        }
        if !moves.is_empty() {
            self.tell("tickets", Some(p.id), None);
        }
        let Some(due) = due(&self.store.releases(p.id).await?, &self.store.planned(p.id).await?) else { return Ok(()) };
        if self.store.running().await?.iter().any(|a| a.product_id == p.id && a.kind == StepKind::Version) {
            return Ok(());
        }
        if due.tickets.iter().all(|t| t.closed_at.is_some_and(|c| c < since)) {
            return self.tag_past(p, &due).await;
        }
        let main = must(&repo, &["rev-parse", "main"]).await?;
        // Only what runs is given a number, and nothing that was not started yet goes with it.
        if p.released_commit.as_deref() != Some(main.as_str()) || !holds(&repo, &main, &due.tickets).await? {
            return Ok(());
        }
        // A main that did not take the number is not tried again; trouble of the computer is, later.
        if let Some((outcome, tried, at)) = self.store.last_version_try(p.id).await?
            && tried.as_ref() == Some(&main)
            && (outcome == Some(Outcome::Work) || at.is_some_and(|at| Utc::now() - at < TimeDelta::minutes(10)))
        {
            return Ok(());
        }
        self.begin(Start { product: p.id, plan: None, ticket: None, kind: StepKind::Version, model: None, fresh: false }).await?;
        Ok(())
    }

    /// A version that was finished before mandalia wrote numbers: tagged where it was, nothing
    /// rewritten.
    async fn tag_past(&self, p: &Product, due: &Due) -> Result<()> {
        let repo = self.repo(&p.slug);
        let commit = match place_of(&repo, due).await? {
            Ok(commit) => match &p.released_commit {
                // It waits until the product runs with the work.
                Some(released) if holds(&repo, released, &due.tickets).await? => Some(commit),
                _ => return Ok(()),
            },
            Err(why) => {
                eprintln!("versions: {} {} is left without a tag: {why}.", p.name, due.number);
                None
            }
        };
        if let Some(commit) = &commit {
            must(&repo, &["update-ref", &tag(due.number), commit]).await?;
        }
        let closed = due.tickets.iter().filter_map(|t| t.closed_at).max();
        self.store.finish_release(due.id, &due.notes, commit.as_deref(), closed).await?;
        self.version_told(p);
        Ok(())
    }

    fn version_told(&self, p: &Product) {
        // A tag alone does not move main, so the copy on GitHub is looked at again.
        self.github.look_again(p.id);
        self.tell("state", Some(p.id), None);
    }

    /// Writes the number into the product, checked like any change, and starts it. Safe to repeat
    /// after a restart at any point.
    pub(crate) async fn version_step(self: &Arc<Self>, a: &Attempt) -> Result<Done> {
        let _turn = self.turn(a.product_id).await;
        let before = self.store.product_by_id(a.product_id).await?;
        let repo = self.repo(&before.slug);
        self.take_in(&before).await?;
        let mut p = self.store.product_by_id(a.product_id).await?;
        let main = must(&repo, &["rev-parse", "main"]).await?;
        let releases = self.store.releases(p.id).await?;
        let running = p.released_commit.as_deref() == Some(main.as_str());
        // Finished just before a restart, and not yet started.
        if !running && releases.iter().any(|r| r.commit_hash.as_deref() == Some(main.as_str())) && must(&repo, &["log", "-1", "--format=%s", &main]).await?.starts_with("Version ") {
            p.main_commit = Some(main);
            return self.release(&p).await;
        }
        let stopped = Done { outcome: Outcome::Stopped, ..Done::ok() };
        let Some(due) = due(&releases, &self.store.planned(p.id).await?) else { return Ok(stopped) };

        let there = git::rev(&repo, &format!("{}^{{commit}}", tag(due.number))).await?;
        let ours = match &there {
            Some(t) => must(&repo, &["log", "-1", "--format=%s", t]).await? == message(due.number),
            None => false,
        };
        let commit = match &there {
            // The number is on main already: a restart came before it was written down.
            Some(t) if ours && git::is_ancestor(&repo, t, &main).await? => t.clone(),
            _ => {
                if !running || !holds(&repo, &main, &due.tickets).await? {
                    return Ok(stopped);
                }
                self.store.input_commit(a.id, &main).await?;
                let shares = self.manifest(&p, &main).await?.shares;
                let commit = written(&repo, &main, shares.as_deref(), due.number, &due.before).await?;
                if commit != main {
                    let (d, _) = self.check_commit(a, &p, &commit, &[]).await?;
                    if d.outcome != Outcome::Ok {
                        if d.outcome == Outcome::Work {
                            eprintln!("versions: {} {} was not written: {}", p.name, due.number, d.end.detail.as_deref().unwrap_or(""));
                            self.store
                                .problem(
                                    &format!("version-{}", p.slug),
                                    &format!("{} could not be given the number {}: its checks fail with it.", p.name, due.number),
                                    "mandalia tries again after the next change.",
                                )
                                .await?;
                        }
                        return Ok(d);
                    }
                }
                commit
            }
        };
        // A tag someone else made is never moved.
        let tagged = there.is_none() || ours;
        if tagged {
            must(&repo, &["update-ref", &tag(due.number), &commit]).await?;
        } else {
            eprintln!("versions: {} {} is left without a tag: a tag with its number is already somewhere else.", p.name, due.number);
        }
        if commit != main && !git::is_ancestor(&repo, &commit, &main).await? {
            // Never over newer work: this fails when main moved, and the version is tried again.
            must(&repo, &["update-ref", "refs/heads/main", &commit, &main]).await?;
        }
        let main = must(&repo, &["rev-parse", "main"]).await?;
        self.store.main_commit(p.id, &main).await?;
        self.store.finish_release(due.id, &due.notes, tagged.then_some(commit.as_str()), None).await?;
        self.store.solved(&format!("version-{}", p.slug)).await?;
        self.version_told(&p);
        if p.released_commit.as_deref() == Some(main.as_str()) {
            return Ok(Done::ok());
        }
        p.main_commit = Some(main);
        self.release(&p).await
    }
}
