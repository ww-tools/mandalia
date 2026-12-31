//! Every product's versions: tickets are planned into them (`Store::place_releases`), and a finished one is written into the
//! product, tagged and described. mandalia's own releases go their own way (`release/auto.mjs`).
use crate::git::{self, must};
use crate::{Engine, products::is_own_way, steps::Done};
use anyhow::Result;
use chrono::{TimeDelta, Utc};
use domain::versions::{self, Number};
use domain::*;
use std::{path::Path, sync::Arc};
use store::{Attempt, Product, Release, versions::Planned, work::Start};

mod files;

/// The message of the commit that carries a number.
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

/// Whether a version step starts the product. One the person stopped is left so.
pub(crate) fn starts(state: RunState) -> bool {
    state != RunState::Stopped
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

/// Whether `commit` is mandalia's write of this version: it has the name, and it holds the version's
/// work or lies right on `from`, the main this attempt set out to write on (all there is to go by
/// when no ticket changed the product). A copied product brings commits with such names.
async fn is_write(repo: &Path, commit: &str, number: Number, tickets: &[Planned], from: Option<&str>) -> Result<bool> {
    let on_from = from.is_some() && git::rev(repo, &format!("{commit}^")).await?.as_deref() == from;
    Ok((on_from || tickets.iter().any(|t| t.merged_commit.is_some()) && holds(repo, commit, tickets).await?) && must(repo, &["log", "-1", "--format=%s", commit]).await? == message(number))
}

/// Whether the tag with this number is on mandalia's own write of this version, which a restart left
/// unfinished. Any other is someone else's.
async fn ours(repo: &Path, number: Number, tickets: &[Planned], from: Option<&str>) -> Result<bool> {
    let Some(there) = git::rev(repo, &format!("{}^{{commit}}", tag(number))).await? else { return Ok(false) };
    is_write(repo, &there, number, tickets, from).await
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
            // After it: a finished version's number is its package's too.
            self.phase(&format!("the package of {}", c.product.name), self.number_package(&c.product)).await;
        }
        Ok(())
    }

    async fn keep_version(self: &Arc<Self>, p: &Product) -> Result<()> {
        let repo = self.repo(p.home());
        if is_own_way(&repo).await? {
            return Ok(());
        }
        let since = self.store.versions_from(p.id).await?;
        if self.store.place_releases(p.id).await? {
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
        let repo = self.repo(p.home());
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

    /// Writes the number into the product, checked like any change, and starts it unless stopped. Safe to repeat
    /// after a restart at any point.
    pub(crate) async fn version_step(self: &Arc<Self>, a: &Attempt) -> Result<Done> {
        let _turn = self.turn(a.product_id).await;
        let before = self.store.product_by_id(a.product_id).await?;
        let repo = self.repo(before.home());
        self.take_in(&before).await?;
        let mut p = self.store.product_by_id(a.product_id).await?;
        let main = must(&repo, &["rev-parse", "main"]).await?;
        let releases = self.store.releases(p.id).await?;
        let running = p.released_commit.as_deref() == Some(main.as_str());
        // Finished just before a restart, and not yet started.
        if !running && releases.iter().any(|r| r.commit_hash.as_deref() == Some(main.as_str())) && must(&repo, &["log", "-1", "--format=%s", &main]).await?.starts_with("Version ") {
            p.main_commit = Some(main);
            return self.release(&p, true).await;
        }
        let stopped = Done { outcome: Outcome::Stopped, ..Done::ok() };
        let Some(due) = due(&releases, &self.store.planned(p.id).await?) else { return Ok(stopped) };

        let there = git::rev(&repo, &format!("{}^{{commit}}", tag(due.number))).await?;
        let ours = ours(&repo, due.number, &due.tickets, a.input_commit.as_deref()).await?;
        let commit = match &there {
            // The number is on main already: a restart came before it was written down.
            Some(t) if ours && git::is_ancestor(&repo, t, &main).await? => t.clone(),
            _ => {
                // Main may be the write itself, without a tag to show it.
                let moved = is_write(&repo, &main, due.number, &due.tickets, a.input_commit.as_deref()).await?;
                if !(running || moved) || !holds(&repo, &main, &due.tickets).await? {
                    return Ok(stopped);
                }
                // The write never takes its parent's place: a further restart knows it by that. An attempt
                // with none yet notes main even so, or the same main would be tried without end.
                if !moved || a.input_commit.is_none() {
                    self.store.input_commit(a.id, &main).await?;
                }
                let commit = written(&repo, &main, self.manifest(&p, &main).await?.shares.as_deref(), due.number, &due.before).await?;
                if commit != main {
                    let (d, _) = self.check_commit(a, &p, &commit, &[]).await?;
                    if d.outcome != Outcome::Ok {
                        if d.outcome == Outcome::Work {
                            eprintln!("versions: {} {} was not written: {}", p.name, due.number, d.end.detail.as_deref().unwrap_or(""));
                            self.store
                                .problem(
                                    &format!("version-{}", p.home()),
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
        if there.is_none() || ours {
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
        self.store.finish_release(due.id, &due.notes, Some(&commit), None).await?;
        self.store.solved(&format!("version-{}", p.home())).await?;
        self.version_told(&p);
        if p.released_commit.as_deref() == Some(main.as_str()) {
            return Ok(Done::ok());
        }
        p.main_commit = Some(main);
        self.release(&p, true).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::steps::path;
    use std::path::PathBuf;

    const NUMBER: Number = Number(0, 1, 0);

    /// A bare repository with what came before, and a copy of it to work in.
    async fn product(test: &str) -> (PathBuf, PathBuf, PathBuf) {
        git::prepare().await.unwrap();
        let base = std::env::temp_dir().join(format!("mandalia-versions-{test}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let (repo, work) = (base.join("product.git"), base.join("work"));
        must(&base, &["init", "-q", "--bare", "-b", "main", path(&repo).unwrap()]).await.unwrap();
        must(&base, &["clone", "-q", path(&repo).unwrap(), path(&work).unwrap()]).await.unwrap();
        (base, repo, work)
    }

    async fn commit(work: &Path, file: &str, text: &str, message: &str) -> String {
        std::fs::write(work.join(file), text).unwrap();
        must(work, &["add", "-A"]).await.unwrap();
        must(work, &["commit", "-q", "-m", message]).await.unwrap();
        must(work, &["push", "-q", "origin", "HEAD:refs/heads/main"]).await.unwrap();
        must(work, &["rev-parse", "HEAD"]).await.unwrap()
    }

    fn ticket(merged: Option<&str>) -> Planned {
        let merged_commit = merged.map(str::to_owned);
        Planned { id: 1, release_id: Some(1), closed_at: Some(Utc::now()), done: true, backlog: false, repair: false, merged_commit, auto: false, waiting_to_be_sorted: false, says: "A change".into() }
    }

    async fn tagged(repo: &Path) -> Option<String> {
        git::rev(repo, &tag(NUMBER)).await.unwrap()
    }

    #[test]
    fn a_version_does_not_start_a_product_the_person_stopped() {
        assert!(starts(RunState::Running));
        assert!(!starts(RunState::Stopped));
        // Starting and broken ones go on as before.
        assert!(starts(RunState::Starting) && starts(RunState::Broken));
    }

    #[tokio::test]
    async fn a_tag_from_before_the_copy_is_not_this_versions_own() {
        let (base, original, work) = product("copied").await;
        let old = commit(&work, "package.json", "{\n  \"version\": \"0.1.0\"\n}\n", &message(NUMBER)).await;
        must(&original, &["update-ref", &tag(NUMBER), &old]).await.unwrap();
        // Taken in as `adopt` does it: the tags on its history come along.
        let repo = base.join("copy.git");
        must(&base, &["clone", "-q", "--bare", "--no-hardlinks", "--single-branch", "-b", "main", path(&original).unwrap(), path(&repo).unwrap()]).await.unwrap();
        assert_eq!(tagged(&repo).await, Some(old.clone()));
        must(&work, &["remote", "set-url", "origin", path(&repo).unwrap()]).await.unwrap();
        let new = commit(&work, "page.txt", "new\n", "A ticket").await;

        let tickets = [ticket(Some(&new))];
        assert!(!ours(&repo, NUMBER, &tickets, Some(&new)).await.unwrap());
        assert!(!is_write(&repo, &new, NUMBER, &tickets, Some(&new)).await.unwrap());
        // The files say the number already, so nothing has to be written.
        assert_eq!(written(&repo, &new, None, NUMBER, &[]).await.unwrap(), new);
        assert_eq!(tagged(&repo).await, Some(old));
    }

    #[tokio::test]
    async fn an_interrupted_version_is_still_recognised() {
        let (_, repo, work) = product("interrupted").await;
        let start = commit(&work, "package.json", "{\n  \"version\": \"0.0.0\"\n}\n", "Start").await;
        let merged = commit(&work, "page.txt", "new\n", "A ticket").await;
        let tickets = [ticket(Some(&merged)), ticket(None)];
        let write = written(&repo, &merged, None, NUMBER, &[]).await.unwrap();
        assert!(write != merged && write != start);

        // The tag is there and main has not moved yet.
        must(&repo, &["update-ref", &tag(NUMBER), &write]).await.unwrap();
        assert!(ours(&repo, NUMBER, &tickets, None).await.unwrap());
        // Main moved, with the tag and, as beside someone else's tag, without.
        must(&repo, &["update-ref", "refs/heads/main", &write, &merged]).await.unwrap();
        assert!(ours(&repo, NUMBER, &tickets, None).await.unwrap());
        must(&repo, &["update-ref", &tag(NUMBER), &start]).await.unwrap();
        assert!(!ours(&repo, NUMBER, &tickets, None).await.unwrap());
        assert!(is_write(&repo, &write, NUMBER, &tickets, None).await.unwrap());
    }

    #[tokio::test]
    async fn a_version_that_changed_nothing_has_no_write_of_its_own() {
        let (_, repo, work) = product("unchanged").await;
        let old = commit(&work, "page.txt", "start\n", &message(NUMBER)).await;
        must(&repo, &["update-ref", &tag(NUMBER), &old]).await.unwrap();
        // Neither without an attempt's main nor with the commit itself as that.
        for from in [None, Some(old.as_str())] {
            assert!(!ours(&repo, NUMBER, &[ticket(None)], from).await.unwrap());
            assert!(!ours(&repo, NUMBER, &[], from).await.unwrap());
        }
    }

    #[tokio::test]
    async fn a_version_that_changed_nothing_is_recognised_after_a_restart() {
        let (_, repo, work) = product("restarted").await;
        let older = commit(&work, "package.json", "{\n  \"version\": \"0.0.0\"\n}\n", "Start").await;
        let start = commit(&work, "page.txt", "start\n", "By hand").await;
        let write = written(&repo, &start, None, NUMBER, &[]).await.unwrap();
        let (tickets, from) = ([ticket(None)], Some(start.as_str()));

        // The tag is set and main has not moved.
        must(&repo, &["update-ref", &tag(NUMBER), &write]).await.unwrap();
        assert!(ours(&repo, NUMBER, &tickets, from).await.unwrap());
        assert!(!is_write(&repo, &start, NUMBER, &tickets, from).await.unwrap());
        // Main moved, with the tag: it takes the number as it is.
        must(&repo, &["update-ref", "refs/heads/main", &write, &start]).await.unwrap();
        assert!(ours(&repo, NUMBER, &tickets, from).await.unwrap());
        assert_eq!(written(&repo, &write, None, NUMBER, &[]).await.unwrap(), write);
        // Beside someone else's tag.
        must(&repo, &["update-ref", &tag(NUMBER), &older]).await.unwrap();
        assert!(!ours(&repo, NUMBER, &tickets, from).await.unwrap());
        assert!(is_write(&repo, &write, NUMBER, &tickets, from).await.unwrap());
        // Its parent is another commit than the attempt's main, as with one that came with a copy.
        assert!(!is_write(&repo, &write, NUMBER, &tickets, Some(&older)).await.unwrap());
    }

    #[tokio::test]
    #[ignore = "needs a database"]
    async fn a_restarted_version_step_keeps_the_commit_it_started_from() {
        let e = crate::hunt::tests::engine("version_restart").await;
        let p = crate::hunt::tests::product(&e, "ONE").await;
        let (_, _, work) = product("step").await;
        std::fs::write(work.join("mandalia.json"), include_str!("../../../template/mandalia.json")).unwrap();
        let start = commit(&work, "package.json", "{\n  \"version\": \"0.0.0\"\n}\n", "Start").await;
        let repo = e.repo(p.home());
        must(&work, &["clone", "-q", "--bare", path(&work).unwrap(), path(&repo).unwrap()]).await.unwrap();
        e.store.released(p.id, &start, false).await.unwrap();
        let release = e.store.add_release(p.id, "0.1.0", "").await.unwrap();
        let ticket = crate::hunt::tests::ticket(&e, &p, "Nothing to change").await;
        e.store.plan_into(ticket, None, release).await.unwrap();
        e.store.set_status(ticket, Status::Done, Some(Resolution::Done), "mandalia").await.unwrap();
        let a = e.store.start(&Start { product: p.id, plan: None, ticket: None, kind: StepKind::Version, model: None, fresh: false }).await.unwrap().unwrap();

        // Stopped in its check: there is no Docker here.
        let _ = e.version_step(&a).await;
        let a = e.store.attempt(a.id).await.unwrap();
        assert_eq!(a.input_commit, Some(start.clone()));
        // As a restart right after main moved leaves it.
        let write = written(&repo, &start, None, NUMBER, &[]).await.unwrap();
        must(&repo, &["update-ref", "refs/heads/main", &write, &start]).await.unwrap();
        // The start of the version fails here too, after it is written down.
        let _ = e.version_step(&a).await;
        assert_eq!(e.store.attempt(a.id).await.unwrap().input_commit, Some(start));
        assert_eq!(tagged(&repo).await, Some(write.clone()));
        assert_eq!(e.store.release(release).await.unwrap().commit_hash, Some(write));
    }

    #[tokio::test]
    #[ignore = "needs a database"]
    async fn a_hand_named_version_commit_is_noted_as_tried() {
        let e = crate::hunt::tests::engine("version_hand_named").await;
        let p = crate::hunt::tests::product(&e, "ONE").await;
        let (_, _, work) = product("hand").await;
        std::fs::write(work.join("mandalia.json"), include_str!("../../../template/mandalia.json")).unwrap();
        let merged = commit(&work, "package.json", "{\n  \"version\": \"0.0.0\"\n}\n", "A ticket").await;
        // The person's own, with the name of the number that is due: the files do not say it yet.
        let by_hand = commit(&work, "page.txt", "new\n", &message(NUMBER)).await;
        let repo = e.repo(p.home());
        must(&work, &["clone", "-q", "--bare", path(&work).unwrap(), path(&repo).unwrap()]).await.unwrap();
        e.store.released(p.id, &by_hand, false).await.unwrap();
        let release = e.store.add_release(p.id, "0.1.0", "").await.unwrap();
        let ticket = crate::hunt::tests::ticket(&e, &p, "A change").await;
        e.store.merged(ticket, p.id, &merged).await.unwrap();
        e.store.plan_into(ticket, None, release).await.unwrap();
        e.store.set_status(ticket, Status::Done, Some(Resolution::Done), "mandalia").await.unwrap();
        let a = e.store.start(&Start { product: p.id, plan: None, ticket: None, kind: StepKind::Version, model: None, fresh: false }).await.unwrap().unwrap();

        // Stopped in its check: there is no Docker here.
        let _ = e.version_step(&a).await;
        assert_eq!(e.store.attempt(a.id).await.unwrap().input_commit, Some(by_hand));
    }
}
