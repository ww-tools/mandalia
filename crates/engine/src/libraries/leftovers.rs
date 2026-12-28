//! What a product keeps of its own although a library has it. Only the library's own finder,
//! `design/drift.mjs`, says what that is. It is run from the folder to look at, with the library
//! in `vendor/<slug>`: each line it prints is one finding, `exception: ...` lines are what is kept
//! on purpose with the reason, and it ends with an error when something is left.
//! The checks of a step run it too (`images/step/check.mjs`).
use super::{From, Known, Shelf, folder_in, manifest_at, updates};
use crate::git::{self, must};
use crate::{Engine, docker::Spec};
use anyhow::{Context, Result};
use chrono::{DateTime, TimeDelta, Utc};
use domain::libraries::{CopyState, Leftovers, Libraries, OwnParts, WatchedProduct};
use domain::results::Criterion;
use domain::{CriterionKind, Priority, Resolution, Status};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;
use store::tickets::{Edit, Filter, NewTicket};
use store::{Product, Ticket};
use tokio::fs;

const FINDER: &str = "design/drift.mjs";
/// Under what the results are kept.
const KEPT: &str = "leftovers";
/// What mandalia itself is looked through by, as its own check does.
const OWN_FOLDERS: [&str; 4] = ["web", "template", "crates", "images"];
const LIMIT: Duration = Duration::from_secs(120);
/// A ticket with this label is moving a product to a library.
const MOVES: &str = "moves-to-library";

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Found {
    left: Vec<String>,
    exceptions: Vec<String>,
}

/// The last look at one product for one library.
#[derive(Clone, Serialize, Deserialize)]
struct Seen {
    main: String,
    /// The version of the library that looked.
    finder: String,
    at: DateTime<Utc>,
    /// None when the finder could not be run.
    found: Option<Found>,
    /// What a ticket may ask to remove, see `asks`. None when that finder could not be run.
    ask: Option<Vec<String>>,
}

/// By product and library.
type Records = BTreeMap<String, Seen>;

fn record(product: &str, library: &str) -> String {
    format!("{product} {library}")
}

/// Once a day, and at once when the product or the library has another version.
fn due(seen: Option<&Seen>, main: &str, finder: &str, now: DateTime<Utc>) -> bool {
    seen.is_none_or(|s| s.main != main || s.finder != finder || now - s.at >= TimeDelta::days(1))
}

/// What the finder said. None when it failed without naming anything: it broke, and that says
/// nothing about the product.
fn found(ok: bool, said: &str, folder: &str) -> Option<Found> {
    let at = if folder.is_empty() { String::new() } else { format!("{folder}/") };
    let mut all = Found::default();
    for line in said.lines().map(str::trim).filter(|l| !l.is_empty()) {
        match line.strip_prefix("exception:") {
            Some(e) => all.exceptions.push(format!("{at}{}", e.trim())),
            None if !ok => all.left.push(format!("{at}{line}")),
            None => {}
        }
    }
    (ok || !all.left.is_empty()).then_some(all)
}

/// Whose finder says what a ticket may ask for.
#[derive(Debug, PartialEq, Eq)]
enum Asks {
    Newest,
    /// The one in the product's own copy.
    Copy,
    Nothing,
}

/// `copy`: the tree of the product's copy of the library, and whether that brings a finder. A
/// product with a copy is only asked for what that version has. What a newer one adds comes with
/// its update ticket, and not at all while the person refused it or it does not fit.
fn asks(copy: Option<(&str, bool)>, newest: &str) -> Asks {
    match copy {
        Some((tree, _)) if tree == newest => Asks::Newest,
        Some((_, true)) => Asks::Copy,
        Some((_, false)) => Asks::Nothing,
        None => Asks::Newest,
    }
}

/// Without line numbers, so that an exception that only moved is not a new one.
fn placeless(line: &str) -> String {
    line.split(':').filter(|p| p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit())).collect::<Vec<_>>().join(":")
}

/// Those of `now` that were not there before.
fn added(before: &[String], now: &[String]) -> Vec<String> {
    let mut old: Vec<String> = before.iter().map(|l| placeless(l)).collect();
    let new = |line: &&String| match old.iter().position(|o| *o == placeless(line)) {
        Some(at) => {
            old.swap_remove(at);
            false
        }
        None => true,
    };
    now.iter().filter(new).cloned().collect()
}

/// The folders of a product the finder is run from: its root, but mandalia's own parts for mandalia.
async fn folders(repo: &Path, commit: &str) -> Result<&'static [&'static str]> {
    for folder in OWN_FOLDERS {
        if folder_in(repo, commit, folder).await?.is_none() {
            return Ok(&[""]);
        }
    }
    Ok(&OWN_FOLDERS)
}

/// `place`: where the product has the library, see `Shelf::place`.
fn finder_from(place: &str, folder: &str) -> String {
    let up = if folder.is_empty() { "" } else { "../" };
    format!("{up}{place}/{FINDER}")
}

/// The command that must pass when a ticket has removed the leftovers.
fn command(place: &str, folders: &[&str]) -> String {
    match folders {
        // A package is installed beside the package.json that names it, which may be a folder down.
        _ if place.starts_with("node_modules/") => format!("node $(ls -d {place} */{place} 2>/dev/null | head -n1)/{FINDER}"),
        [""] => format!("node {}", finder_from(place, "")),
        _ => format!("for d in {}; do (cd $d && node {}) || exit 1; done", folders.join(" "), finder_from(place, "d")),
    }
}

/// A ticket that mandalia filed for the leftovers of one library. One that mandalia closed
/// itself lost its label, so every closed one here was closed by the person or finished.
struct Own {
    ticket: i64,
    status: Status,
    resolution: Option<Resolution>,
    body: String,
    /// Made simpler by mandalia, whose words then stand.
    simplified: bool,
    /// The person pressed Undo on it.
    undone: bool,
}

#[derive(Debug, PartialEq, Eq)]
enum Step {
    Nothing,
    File,
    Update(i64),
    Close(i64),
}

/// What to do so that leftovers have their one ticket. `moving`: a ticket that moves the product
/// to a library is open. A ticket the person set aside is only brought up to date. One they
/// dropped or undid, or that finished only as a simpler version, is not filed again.
fn step(left: &[String], mine: &[Own], moving: bool, body: &str) -> Step {
    if let Some(open) = mine.iter().find(|t| t.status != Status::Done) {
        return match open.status {
            Status::Todo if left.is_empty() => Step::Close(open.ticket),
            Status::Todo | Status::Backlog if !left.is_empty() && open.body != body && !(open.simplified && open.status == Status::Todo) => Step::Update(open.ticket),
            Status::Todo | Status::Backlog | Status::InProgress | Status::InReview | Status::NeedsYou | Status::Done => Step::Nothing,
        };
    }
    // The simpler version of a ticket no longer asks for every part to go. Filing again after it
    // would repeat for ever.
    let refused = mine.iter().any(|t| t.resolution != Some(Resolution::Done) || t.simplified || t.undone);
    if left.is_empty() || moving || refused { Step::Nothing } else { Step::File }
}

fn parts(n: usize) -> String {
    if n == 1 { "1 part".into() } else { format!("{n} parts") }
}

/// What the ticket says. `has`: where the product has the library already. `address`: where its
/// package is, when it is given out as one.
fn words(library: &str, slug: &str, product: &str, left: &[String], has: Option<&str>, address: Option<&str>) -> String {
    let list: Vec<String> = left.iter().map(|l| format!("- {l}")).collect();
    let from = match (has, address) {
        (Some(at), _) => format!("Use the ones in {at} and remove these. Leave that {} as it is.", if at.starts_with("vendor/") { "copy" } else { "package" }),
        (None, Some(address)) => format!("Use the ones of {library} and remove these: add the package to package.json, at exactly {address}. Never copy it into the product."),
        (None, None) => format!("Use the ones of {library} and remove these: copy /in/libraries/{slug} to vendor/{slug} and name it in mandalia.json under \"libraries\"."),
    };
    let accepts = has.map_or_else(|| if address.is_some() { "its finder".to_owned() } else { format!("vendor/{slug}/{FINDER}") }, |at| format!("{at}/{FINDER}"));
    format!("{product} has {} of its own that {library} has:\n\n{}\n\n{from} Where one really has to stay, excuse it the way {accepts} accepts, with the reason.", parts(left.len()), list.join("\n"))
}

fn label(library: &str) -> String {
    format!("leftovers:{library}")
}

impl Shelf {
    /// The version of a library's newest release, when it brings a finder.
    async fn finder(&self, library: &str) -> Result<Option<String>> {
        let has = match self.find(library).await {
            Some(From::Product(p, released, folder)) => git::rev(&p.repo, &format!("{released}:{folder}/{FINDER}")).await?.is_some(),
            Some(From::Template(dir)) => dir.join(FINDER).is_file(),
            None => false,
        };
        Ok(if has { self.newest(library).await? } else { None })
    }
}

impl Engine {
    async fn records(&self) -> Result<Records> {
        Ok(self.store.kept(KEPT).await?.and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default())
    }

    /// Runs the finder of `library` over `commit`: the newest one, or with `copy` the one in that
    /// commit's copy. It can only read, has no network and is stopped after a while.
    async fn find_leftovers(&self, shelf: &Shelf, repo: &Path, commit: &str, library: &str, copy: Option<&str>) -> Result<Found> {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let inside = format!("looks/{}-{n}", std::process::id());
        let at = self.config.data.join(&inside);
        let _ = fs::remove_dir_all(&at).await;
        let done = async {
            git::export(repo, commit, &at).await?;
            let (place, from, tree) = shelf.place(repo, copy.unwrap_or(commit), library).await;
            let there = at.join(&place);
            let _ = fs::remove_dir_all(&there).await;
            match copy {
                Some(_) => git::export(&from, &tree, &there).await?,
                None => shelf.put(library, &there).await?,
            }
            let mut all = Found::default();
            for folder in folders(repo, commit).await? {
                let spec = Spec {
                    name: format!("{}-look-{n}", self.config.name),
                    kind: "helper",
                    image: self.config.step_image.clone(),
                    mounts: vec![(format!("{}:{inside}", self.volume("data")), "/workspace".into(), true)],
                    env: vec![("HOME".into(), "/tmp".into())],
                    cpus: 1,
                    memory_gb: 2,
                    workdir: format!("/workspace/{folder}"),
                    command: vec!["node".into(), finder_from(&place, folder)],
                    ..Spec::default()
                };
                let out = self.docker.run_to_end(&spec, LIMIT).await?;
                let said = found(out.ok, &out.stdout, folder).with_context(|| format!("the finder of {library} broke: {}", crate::run::tail(&out.stderr, 600)))?;
                all.left.extend(said.left);
                all.exceptions.extend(said.exceptions);
            }
            anyhow::Ok(all)
        }
        .await;
        let _ = fs::remove_dir_all(&at).await;
        done
    }

    /// For the reviewer: the exceptions that the change at `head` adds. None when there are none.
    pub(crate) async fn new_exceptions(&self, slug: &str, head: &str) -> Option<String> {
        let repo = self.repo(slug);
        let list = async {
            let shelf = self.shelf().await?;
            let mut list = vec![];
            let mut libraries = manifest_at(&repo, head).await.map(|m| m.libraries).unwrap_or_default();
            libraries.extend(shelf.packages_in(&repo, head).await);
            for library in libraries {
                let (_, from, tree) = shelf.place(&repo, head, &library).await;
                if git::rev(&from, &format!("{tree}:{FINDER}")).await?.is_none() {
                    continue;
                }
                let before = self.find_leftovers(&shelf, &repo, "main", &library, Some(head)).await?;
                let now = self.find_leftovers(&shelf, &repo, head, &library, Some(head)).await?;
                list.extend(added(&before.exceptions, &now.exceptions).iter().map(|e| format!("- {library}: {e}")));
            }
            anyhow::Ok(list)
        };
        match list.await {
            Ok(list) => (!list.is_empty()).then(|| format!("New exceptions in this change:\n{}\n", list.join("\n"))),
            Err(why) => {
                eprintln!("the exceptions of {slug}: {why:#}");
                Some("The exceptions could not be listed. Look for new ones in the change itself.\n".into())
            }
        }
    }

    /// Looks through the main version of every product with each newest finder, when that is
    /// due, and keeps the one ticket for what is left. No Claude.
    pub(crate) async fn watch_leftovers(&self) -> Result<()> {
        let Ok(_one) = self.looking.try_lock() else { return Ok(()) };
        let shelf = self.shelf().await?;
        let mut records = self.records().await?;
        let mut watched = vec![];
        for library in shelf.names().await? {
            let Some(finder) = shelf.finder(&library).await? else { continue };
            for p in &shelf.products {
                let Some(main) = &p.main else { continue };
                // Not the library itself, nor one the library is built from.
                if p.slug == library || shelf.reaches(&library, &p.slug).await || manifest_at(&p.repo, main).await.is_none() {
                    continue;
                }
                let key = record(&p.slug, &library);
                if due(records.get(&key), main, &finder, Utc::now()) {
                    let found = self.find_leftovers(&shelf, &p.repo, main, &library, None).await;
                    let found = found.map_err(|why| eprintln!("the leftovers of {}: {why:#}", p.slug)).ok();
                    let ask = self.asked_for(&shelf, p, main, &library, &finder, found.as_ref()).await;
                    let ask = ask.map_err(|why| eprintln!("the leftovers of {}: {why:#}", p.slug)).ok();
                    records.insert(key.clone(), Seen { main: main.clone(), finder: finder.clone(), at: Utc::now(), found, ask });
                    self.store.keep(KEPT, Some(&serde_json::to_value(&records)?)).await?;
                    self.tell("state", None, None);
                }
                watched.push((p.slug.clone(), library.clone(), key));
            }
        }
        if records.len() > watched.len() {
            records.retain(|k, _| watched.iter().any(|w| w.2 == *k));
            self.store.keep(KEPT, Some(&serde_json::to_value(&records)?)).await?;
        }
        for (product, library, key) in &watched {
            let Some(seen) = records.get(key) else { continue };
            let Some(ask) = &seen.ask else { continue };
            // One that goes wrong holds up no other.
            if let Err(why) = self.keep_ticket(&shelf, product, library, seen, ask).await {
                eprintln!("the leftover ticket of {product}: {why:#}");
            }
        }
        Ok(())
    }

    /// The leftovers a ticket may ask to remove. `newest` is what the newest finder found.
    async fn asked_for(&self, shelf: &Shelf, p: &Known, main: &str, library: &str, finder: &str, newest: Option<&Found>) -> Result<Vec<String>> {
        let package = shelf.package_in(&p.repo, main, library).await.is_some();
        let uses = package || manifest_at(&p.repo, main).await.is_some_and(|m| m.libraries.iter().any(|l| l == library));
        let (_, from, at) = shelf.place(&p.repo, main, library).await;
        let tree = if uses { git::rev(&from, &at).await? } else { None };
        let brings = git::rev(&from, &format!("{at}/{FINDER}")).await?.is_some();
        Ok(match asks(tree.as_deref().map(|t| (t, brings)), finder) {
            Asks::Newest => newest.context("the newest finder did not run")?.left.clone(),
            Asks::Copy => self.find_leftovers(shelf, &p.repo, main, library, Some(main)).await?.left,
            Asks::Nothing => vec![],
        })
    }

    async fn leftover_tickets(&self, key: &str, library: &str) -> Result<(Vec<Ticket>, bool)> {
        let all = self.store.tickets(&Filter { product: Some(key.to_owned()), ..Filter::default() }).await?;
        let moving = all.iter().any(|t| t.status != Status::Done && t.labels.iter().any(|l| l == MOVES));
        let label = label(library);
        Ok((all.into_iter().filter(|t| t.labels.contains(&label)).collect(), moving))
    }

    async fn keep_ticket(&self, shelf: &Shelf, product: &str, library: &str, seen: &Seen, left: &[String]) -> Result<()> {
        let looked = seen.main.as_str();
        let Some(card) = self.store.products().await?.into_iter().find(|c| c.product.slug == product) else { return Ok(()) };
        let (tickets, moving) = self.leftover_tickets(&card.product.key, library).await?;
        // Read after the tickets: one that just finished has moved main, and what was seen is old.
        let p: Product = self.store.product_by_id(card.product.id).await?;
        if p.main_commit.as_deref() != Some(looked) {
            return Ok(());
        }
        let name = shelf.product(library).map_or(library, |l| &l.name);
        let (place, from, tree) = shelf.place(&self.repo(product), looked, library).await;
        let has = git::rev(&from, &tree).await?.is_some().then_some(place.as_str());
        let package = shelf.address_of(library).await;
        // Without a copy the ticket puts the newest one in, so that one is asked about here too.
        if has.is_none() && self.version_refused(product, library, &seen.finder).await? {
            return Ok(());
        }
        let body = words(name, library, &p.name, left, has, package.as_ref().map(|p| p.1.as_str()));
        let undone = self.store.undone().await?;
        let mine: Vec<Own> =
            tickets.iter().map(|t| Own { ticket: t.id, status: t.status, resolution: t.resolution, body: t.body.clone(), simplified: t.simplified, undone: undone.contains(&t.id) }).collect();
        let id = match step(left, &mine, moving, &body) {
            Step::Nothing => return Ok(()),
            Step::Update(id) => {
                self.store.edit_ticket(id, &Edit { body: Some(body), ..Edit::default() }, "mandalia").await?;
                id
            }
            Step::Close(id) => {
                let labels = tickets.iter().find(|t| t.id == id).map(|t| t.labels.iter().filter(|l| **l != label(library)).cloned().collect());
                self.store.comment(id, "mandalia", &format!("{} has no parts of its own that {name} has any more, so nothing is left to do.", p.name)).await?;
                self.store.edit_ticket(id, &Edit { labels, ..Edit::default() }, "mandalia").await?;
                self.store.set_status(id, Status::Done, Some(Resolution::Dropped), "mandalia").await?;
                id
            }
            Step::File => {
                let place = match (has, &package) {
                    (None, Some((name, _))) => format!("node_modules/{name}"),
                    _ => place.clone(),
                };
                let command = command(&place, folders(&self.repo(product), looked).await?);
                let criteria = vec![
                    Criterion { kind: CriterionKind::Command, text: format!("Nothing of its own is left that {name} has."), run: Some(command) },
                    Criterion { kind: CriterionKind::Screen, text: format!("{} works as it did before.", p.name), run: None },
                ];
                let new = NewTicket {
                    product: p.key.clone(),
                    title: format!("Use {name} instead of own parts"),
                    body: Some(body),
                    priority: Some(Priority::Medium),
                    status: Some(Status::Todo),
                    estimate: Some(3),
                    labels: Some(vec![label(library)]),
                    criteria: Some(criteria),
                    ..NewTicket::default()
                };
                self.store.add_ticket(&new, "mandalia").await?
            }
        };
        self.tell("tickets", Some(p.id), Some(id));
        self.nudge();
        Ok(())
    }

    async fn leftovers(&self, seen: Option<&Seen>, key: &str, library: &str) -> Result<Leftovers> {
        let (tickets, _) = self.leftover_tickets(key, library).await?;
        Ok(Leftovers {
            count: seen.and_then(|s| s.found.as_ref()).map(|f| u32::try_from(f.left.len()).unwrap_or(u32::MAX)),
            failed: seen.is_some_and(|s| s.found.is_none()),
            ticket: tickets.into_iter().find(|t| t.status != Status::Done).map(|t| t.key),
        })
    }

    /// What the page of the product `slug` says about leftovers: its own, and for a library
    /// those of every product.
    pub(super) async fn add_leftovers(&self, shelf: &Shelf, slug: &str, page: &mut Libraries) -> Result<()> {
        let records = self.records().await?;
        let Some(this) = shelf.product(slug) else { return Ok(()) };
        for library in shelf.names().await? {
            if let Some(seen) = records.get(&record(slug, &library)) {
                let name = shelf.product(&library).map_or_else(|| library.clone(), |l| l.name.clone());
                page.own.push(OwnParts { library: name, leftovers: self.leftovers(Some(seen), &this.key, &library).await? });
            }
        }
        if shelf.finder(slug).await?.is_none() {
            return Ok(());
        }
        for p in &shelf.products {
            let Some(main) = &p.main else { continue };
            let Some(m) = manifest_at(&p.repo, main).await else { continue };
            if p.slug == slug || shelf.reaches(slug, &p.slug).await {
                continue;
            }
            let (mut copy, mut since, mut version, mut numbered) = (None, None, None, None);
            if let Some((state, number, standing)) = shelf.standing(p, slug).await {
                (copy, version, numbered) = (Some(state), Some(number), Some(standing));
            } else if m.libraries.iter().any(|l| l == slug) {
                let from = shelf.find(slug).await;
                let had = folder_in(&p.repo, main, &format!("vendor/{slug}")).await?;
                let state = shelf.compare(from.as_ref(), had.as_deref()).await?;
                version = shelf.number_of(slug, had.as_deref()).await?;
                if let (CopyState::Older, Some(From::Product(l, released, folder)), Some(had)) = (state, &from, &had)
                    && let Some(commit) = updates::version(l, released, folder, had).await?
                {
                    since = Some(must(&l.repo, &["show", "-s", "--format=%cI", &commit]).await?);
                }
                copy = Some(state);
            }
            let seen = records.get(&record(&p.slug, slug));
            let exceptions = seen.and_then(|s| s.found.as_ref()).map(|f| f.exceptions.clone()).unwrap_or_default();
            page.products.push(WatchedProduct { key: p.key.clone(), name: p.name.clone(), copy, since, version, numbered, leftovers: self.leftovers(seen, &p.key, slug).await?, exceptions });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn own(ticket: i64, status: Status, resolution: Option<Resolution>, body: &str) -> Own {
        Own { ticket, status, resolution, body: body.into(), simplified: false, undone: false }
    }

    #[test]
    fn leftovers_become_one_ticket() {
        let left = vec!["src/ui/Button.tsx: Petal has Button".to_owned()];
        assert_eq!(step(&left, &[], false, "new"), Step::File);
        // The next day, and the day after: the same ticket, brought up to date when the list changed.
        assert_eq!(step(&left, &[own(1, Status::Todo, None, "new")], false, "new"), Step::Nothing);
        assert_eq!(step(&left, &[own(1, Status::Todo, None, "old")], false, "new"), Step::Update(1));
        for under_way in [Status::InProgress, Status::InReview, Status::NeedsYou] {
            assert_eq!(step(&left, &[own(1, under_way, None, "old")], false, "new"), Step::Nothing);
        }
        // Set aside, it stays there; dropped, it is not asked again. Finished and back again is new.
        assert_eq!(step(&left, &[own(1, Status::Backlog, None, "old")], false, "new"), Step::Update(1));
        assert_eq!(step(&[], &[own(1, Status::Backlog, None, "old")], false, "new"), Step::Nothing);
        assert_eq!(step(&left, &[own(1, Status::Done, Some(Resolution::Dropped), "")], false, "new"), Step::Nothing);
        assert_eq!(step(&left, &[own(1, Status::Done, Some(Resolution::Done), "")], false, "new"), Step::File);
        let simpler = Own { simplified: true, ..own(1, Status::Done, Some(Resolution::Done), "") };
        assert_eq!(step(&left, &[simpler], false, "new"), Step::Nothing);
        // Undone, the part is back because the person wants it: not asked again.
        let undone = Own { undone: true, ..own(1, Status::Done, Some(Resolution::Done), "") };
        assert_eq!(step(&left, &[undone], false, "new"), Step::Nothing);
        assert_eq!(step(&[], &[own(1, Status::Todo, None, "old")], false, "new"), Step::Close(1));
        assert_eq!(step(&[], &[], false, "new"), Step::Nothing);
        // Looked again after a day or at another version, not at every round.
        let now = Utc::now();
        let seen = Seen { main: "a".into(), finder: "f".into(), at: now, found: None, ask: None };
        assert!(!due(Some(&seen), "a", "f", now + TimeDelta::hours(23)));
        for (main, finder, later) in [("a", "f", 24), ("b", "f", 0), ("a", "g", 0)] {
            assert!(due(Some(&seen), main, finder, now + TimeDelta::hours(later)));
        }
        assert!(words("Petal", "petal", "Shop", &left, None, None).contains("1 part of its own that Petal has:\n\n- src/ui/Button.tsx"));
    }

    #[test]
    fn no_leftover_ticket_while_the_move_is_open() {
        let left = vec!["a".to_owned()];
        assert_eq!(step(&left, &[], true, "new"), Step::Nothing);
        assert_eq!(step(&left, &[], false, "new"), Step::File);
    }

    /// A newer version, refused or not fitting, must not come in through the leftover ticket.
    #[test]
    fn a_product_with_a_copy_is_asked_only_for_what_its_version_has() {
        assert_eq!(asks(None, "two"), Asks::Newest);
        assert_eq!(asks(Some(("two", true)), "two"), Asks::Newest);
        assert_eq!(asks(Some(("one", true)), "two"), Asks::Copy);
        assert_eq!(asks(Some(("one", false)), "two"), Asks::Nothing);
        let left = ["src/Dialog.tsx".to_owned()];
        assert!(!words("Petal", "petal", "Shop", &left, Some("vendor/petal"), None).contains("/in/libraries"));
        assert!(words("Petal", "petal", "Shop", &left, None, None).contains("copy /in/libraries/petal to vendor/petal"));
    }

    #[test]
    fn what_the_finder_says_is_read_and_a_broken_one_says_nothing() {
        let said = "a.ts:3: has Button\n\nexception: b.ts:4: no touch there\n";
        let all = found(false, said, "web").unwrap();
        assert_eq!((all.left, all.exceptions), (vec!["web/a.ts:3: has Button".to_owned()], vec!["web/b.ts:4: no touch there".to_owned()]));
        // Ending well, only the exceptions count.
        assert_eq!(found(true, "looked at 3 files\n", "").unwrap(), Found::default());
        assert_eq!(found(false, "", ""), None);
        let before = ["b.ts:4: why".to_owned()];
        assert_eq!(added(&before, &["b.ts:9: why".to_owned(), "b.ts:12: why".to_owned()]), ["b.ts:12: why"]);
        assert_eq!(command("vendor/petal", &[""]), "node vendor/petal/design/drift.mjs");
        assert!(command("node_modules/petal", &[""]).contains("ls -d node_modules/petal */node_modules/petal"));
        assert_eq!(command("vendor/petal", &OWN_FOLDERS), "for d in web template crates images; do (cd $d && node ../vendor/petal/design/drift.mjs) || exit 1; done");
    }

    /// The owner's own example: what a new product starts with has nothing a library has.
    #[tokio::test]
    async fn a_new_product_from_the_template_has_no_leftovers() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let work = std::env::temp_dir().join(format!("mandalia-new-product-{}", std::process::id()));
        let _ = fs::remove_dir_all(&work).await;
        fs::create_dir_all(&work).await.unwrap();
        crate::products::from_template(&root.join("template"), &work, "shop", "Shop").await.unwrap();
        assert!(work.join("src/App.tsx").is_file());
        // The libraries mandalia itself uses, and those that came with the template.
        for at in [root.join("vendor"), root.join("template/vendor")] {
            let Ok(mut libraries) = fs::read_dir(&at).await else { continue };
            while let Some(library) = libraries.next_entry().await.unwrap() {
                let finder = library.path().join(FINDER);
                if finder.is_file() {
                    let out = tokio::process::Command::new("node").arg(finder.canonicalize().unwrap()).current_dir(&work).output().await.unwrap();
                    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stdout));
                }
            }
        }
        fs::remove_dir_all(work).await.unwrap();
    }
}
