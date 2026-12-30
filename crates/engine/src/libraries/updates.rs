//! Update tickets: a newer version of a library goes into every product that uses it.
use super::{From, Known, Shelf, folder_in, manifest_at};
use crate::git::{self, must};
use crate::{Engine, brief, run::tail};
use anyhow::{Context, Result};
use domain::libraries::CopyState;
use domain::versions::Number;
use domain::{Resolution, Status};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use store::tickets::{Filter, Update};
use store::{Attempt, Product, ProductCard, Ticket};
use tokio::fs;

/// One product's use of one library, by their short names.
#[derive(Debug)]
struct Use {
    product: String,
    library: String,
    state: CopyState,
    /// What main has, the number of its package or the tree of its copy, and what it is to have
    /// (`Shelf::target`). No newest: the library is gone.
    had: String,
    newest: String,
    /// What else the newest one's content goes by, see `Shelf::same_as`.
    also: Vec<String>,
    /// What the version that runs has. Empty when there is none.
    runs: String,
}

impl Use {
    /// Main holds another copy than the product runs with: merged, and not released yet or the
    /// version with it did not start.
    fn landed(&self) -> bool {
        self.had != self.runs
    }
}

/// Whether going from `had` to `newest` moves a copy to the package: from a tree to a number.
fn moving(had: &str, newest: &str) -> bool {
    Number::parse(had).is_none() && Number::parse(newest).is_some()
}

/// The copy to tell the news from: the one that runs, so that a ticket started again after its
/// copy reached main still says what is new.
fn since<'a>(runs: &'a str, had: &'a str) -> &'a str {
    if runs.is_empty() { had } else { runs }
}

/// Where an update ticket stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Stands {
    Waiting,
    /// Also while it waits for an answer.
    UnderWay,
    /// mandalia gave up on it.
    SetAside,
    /// The person put it in Backlog.
    Held,
    /// Closed because the person did not want its version: dropped by them, or undone.
    Refused,
    /// Closed any other way: it landed, or mandalia found nothing left to do.
    Finished,
}

/// An update ticket that there is, as far as the next one is concerned.
pub(super) struct Filed {
    pub ticket: i64,
    pub product: String,
    pub library: String,
    tree: String,
    pub stands: Stands,
}

#[derive(Debug)]
enum Act<'a> {
    File(&'a Use),
    /// A newer version before the work started: the same ticket says so.
    Renew(i64, &'a Use),
    /// Set aside, and now there is a newer version to try.
    Afresh(i64, &'a Use),
    /// Nothing is left for it to do.
    Close(i64, Ends),
}

/// Why mandalia closes an update ticket itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ends {
    /// Main and the version that runs hold the newest copy.
    Runs,
    /// The product no longer uses the library, or the library is gone.
    Nothing,
    /// The library is at a version the person refused.
    Refused,
}

/// Whether the person refused the version `newest` for this product and library: the last closed
/// ticket of `mine` (oldest first) that names it, or `also` its content by another name, was dropped by them or undone. It holds for
/// every way a version gets in, with or without another ticket open: asked at one place only,
/// the answer would depend on what else happens to be open.
fn refused<'a>(mine: impl DoubleEndedIterator<Item = &'a Filed>, newest: &str, also: &[String]) -> bool {
    let mut closed = mine.rev().filter(|f| matches!(f.stands, Stands::Refused | Stands::Finished) && (f.tree == newest || also.contains(&f.tree)));
    !newest.is_empty() && closed.next().is_some_and(|f| f.stands == Stands::Refused)
}

/// Why a package is behind `newest`, and the ticket that says more. `landed`: main has it already.
pub(super) fn why<'a>(mine: impl DoubleEndedIterator<Item = &'a Filed> + Clone, newest: &str, also: &[String], landed: bool) -> (Option<&'static str>, Option<i64>) {
    if refused(mine.clone(), newest, also) {
        return (Some("you did not want the newest one"), None);
    }
    let Some(open) = mine.rev().find(|f| !matches!(f.stands, Stands::Refused | Stands::Finished)) else { return (None, None) };
    let why = match open.stands {
        _ if landed => "the version with the newest one does not run yet",
        Stands::SetAside => "the newest one does not fit here yet",
        Stands::Held => "the update is in Backlog",
        Stands::UnderWay => "the newest one is being put in",
        Stands::Waiting | Stands::Refused | Stands::Finished => "the newest one is about to be put in",
    };
    (Some(why), Some(open.ticket))
}

/// `undone`: a ticket that takes this one back is there, and was not dropped.
fn stands(t: &Ticket, undone: bool) -> Stands {
    match t.status {
        Status::Todo => Stands::Waiting,
        Status::InProgress | Status::InReview | Status::NeedsYou => Stands::UnderWay,
        Status::Backlog if t.parked && t.simplified => Stands::SetAside,
        Status::Backlog => Stands::Held,
        Status::Done => closed(t.resolution, t.takes_tree.is_some(), undone),
    }
}

/// Only the person refuses a version. mandalia clears the version of a ticket it drops itself.
fn closed(resolution: Option<Resolution>, names_version: bool, undone: bool) -> Stands {
    if undone || (resolution == Some(Resolution::Dropped) && names_version) { Stands::Refused } else { Stands::Finished }
}

/// What an update ticket starts its checks on.
#[derive(Debug, PartialEq, Eq)]
enum Begins {
    /// Main with the newest copy put in.
    Copy(String),
    /// Main itself: the copy is in already, and the product does not run with it yet.
    Main,
    /// Nothing is left to do.
    Close,
}

/// `taken` is the commit with the newest copy, if main does not hold it; `has_copy`: the product
/// names the library and holds a copy of it. A version the person refused is not taken: the
/// ticket then goes on with what main has, or is closed.
fn begins(taken: Option<String>, has_copy: bool, landed: bool, refused: bool) -> Begins {
    match taken {
        Some(head) if has_copy && !refused => Begins::Copy(head),
        _ if has_copy && landed => Begins::Main,
        _ => Begins::Close,
    }
}

/// How a ticket that mandalia closes ends. `ran`: its own merge is in the version that runs.
fn ending(ends: Ends, ran: bool, name: &str) -> (Resolution, String) {
    match ends {
        Ends::Runs if ran => (Resolution::Done, format!("The product now runs with the newest {name}.")),
        Ends::Refused => {
            (Resolution::Dropped, format!("{name} is back at a version you did not want here, so nothing is put in. The product stays on the version it has. A newer {name} is offered again."))
        }
        Ends::Runs | Ends::Nothing => (Resolution::Dropped, "Nothing is left to do here: the product has the newest version already, or no longer uses the library.".into()),
    }
}

/// What the person is told when every try failed. `landed`: the copy is in, and it is the
/// version with it that does not start.
pub(crate) fn set_aside(name: &str, landed: bool, last: &str) -> String {
    if landed {
        format!("The newest {name} is in, but the version with it does not start. The version before it goes on running.{last}\n\nA newer {name} tries again, and so does moving this to To do.")
    } else {
        format!(
            "The newest {name} does not fit here yet, so this is set aside. The product stays on the version it has and goes on working. A newer {name} starts this again, and so does moving it to To do.{last}"
        )
    }
}

/// What to do so that each older copy has its one update ticket. `filed` is oldest first.
/// Two facts decide, never one nearby sign: what the product runs with (`Use::landed`), and what
/// the person refused (`Stands::Refused`).
fn plan<'a>(uses: &'a [Use], filed: &[Filed]) -> Vec<Act<'a>> {
    let mut acts = vec![];
    let of = |u: &Use, f: &Filed| f.product == u.product && f.library == u.library;
    let closed = |f: &Filed| matches!(f.stands, Stands::Refused | Stands::Finished);
    // A product that is gone, or no longer names the library.
    acts.extend(filed.iter().filter(|f| !closed(f) && f.stands != Stands::UnderWay && !uses.iter().any(|u| of(u, f))).map(|f| Act::Close(f.ticket, Ends::Nothing)));
    for u in uses {
        let mine: Vec<&Filed> = filed.iter().filter(|f| of(u, f)).collect();
        let open: Vec<&Filed> = mine.iter().copied().filter(|f| !closed(f)).collect();
        // Not the version the person refused, whatever else is open. A finished ticket says
        // nothing: the library may have gone back since, and come to this version again.
        let refused = refused(mine.iter().copied(), &u.newest, &u.also);
        // A library that is gone has no newest version to ask for.
        let wanted = u.state == CopyState::Older && !u.newest.is_empty() && !refused;
        // A copy that was changed is for the checks to report, not to be written over.
        if u.state == CopyState::Changed {
            continue;
        }
        // Main having the copy is not the product having it: until the version with it runs, the
        // ticket stays, set aside or not.
        let stays = wanted || u.landed();
        let kept = open.iter().rev().find(|f| f.stands == Stands::UnderWay).or(open.last()).filter(|f| stays || f.stands == Stands::UnderWay).map(|f| f.ticket);
        let ends = match u.state {
            CopyState::Newest if !u.landed() => Ends::Runs,
            CopyState::Older if refused => Ends::Refused,
            CopyState::Newest | CopyState::Older | CopyState::Changed | CopyState::Gone => Ends::Nothing,
        };
        acts.extend(open.iter().filter(|f| Some(f.ticket) != kept && f.stands != Stands::UnderWay).map(|f| Act::Close(f.ticket, ends)));
        match open.iter().find(|f| Some(f.ticket) == kept) {
            Some(f) if wanted && f.tree != u.newest => match f.stands {
                Stands::Waiting | Stands::Held => acts.push(Act::Renew(f.ticket, u)),
                Stands::SetAside => acts.push(Act::Afresh(f.ticket, u)),
                // It takes the newest when it starts; what comes after that gets the next ticket.
                Stands::UnderWay | Stands::Refused | Stands::Finished => {}
            },
            Some(_) => {}
            None if wanted => acts.push(Act::File(u)),
            None => {}
        }
    }
    acts
}
impl Shelf {
    /// The tree of what a library shares now.
    pub(super) async fn newest(&self, library: &str) -> Result<Option<String>> {
        Ok(match self.find(library).await {
            Some(From::Product(p, released, folder)) => folder_in(&p.repo, released, &folder).await?,
            Some(From::Template(dir)) => Some(git::tree_of(&dir).await?),
            None => None,
        })
    }

    async fn uses(&self) -> Vec<Use> {
        let mut uses = vec![];
        for p in &self.products {
            let Some(main) = &p.main else { continue };
            let Some(m) = manifest_at(&p.repo, main).await else { continue };
            let mut named = self.used(&p.repo, main).await;
            let mut packaged = self.packages_in(&p.repo, main).await;
            packaged.extend(self.gone_packages(&p.repo, main).await);
            named.extend(packaged.iter().cloned());
            for library in &named {
                // mandalia's own copies follow a library that is a product here, never what came with it.
                if !m.libraries.contains(library) && !packaged.contains(library) && self.product(library).is_none() {
                    continue;
                }
                let one = async {
                    let newest = self.target(&p.repo, main, library).await?;
                    let want = newest.as_deref().unwrap_or_default();
                    let had = self.holds(&p.repo, main, library, want).await?;
                    let runs = match &p.released {
                        Some(released) => self.holds(&p.repo, released, library, want).await?,
                        None => None,
                    };
                    let state = match had.as_deref().and_then(Number::parse) {
                        Some(_) if newest.is_none() => CopyState::Gone,
                        Some(n) if Some(n) >= Number::parse(want) => CopyState::Newest,
                        Some(_) => CopyState::Older,
                        None => match self.compare(self.find(library).await.as_ref(), had.as_deref()).await? {
                            CopyState::Newest if moving("", want) => CopyState::Older,
                            state @ (CopyState::Newest | CopyState::Older | CopyState::Changed | CopyState::Gone) => state,
                        },
                    };
                    anyhow::Ok(Use {
                        product: p.slug.clone(),
                        library: library.clone(),
                        state,
                        had: had.unwrap_or_default(),
                        also: self.same_as(library, newest.as_deref().unwrap_or_default()),
                        newest: newest.unwrap_or_default(),
                        runs: runs.unwrap_or_default(),
                    })
                };
                // One that cannot be read holds up no other.
                match one.await {
                    Ok(u) => uses.push(u),
                    Err(why) => eprintln!("the library {library} of {}: {why:#}", p.slug),
                }
            }
        }
        uses
    }

    /// Makes the newest version of a library known to `repo`, and gives its tree.
    async fn bring(&self, library: &str, repo: &Path) -> Result<Option<String>> {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let (Some(newest), Some(from)) = (self.newest(library).await?, self.find(library).await) else { return Ok(None) };
        let p = match from {
            From::Template(dir) => return Ok(Some(git::add_tree(repo, &dir).await?)),
            From::Product(p, ..) => p,
        };
        let at = std::env::temp_dir().join(format!("mandalia-take-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        let _ = fs::remove_dir_all(&at).await;
        let added = async {
            git::export(&p.repo, &newest, &at).await?;
            git::add_tree(repo, &at).await
        }
        .await;
        let _ = fs::remove_dir_all(&at).await;
        let folder = added?;
        anyhow::ensure!(folder == newest, "the copy of {library} did not come out as it is kept");
        Ok(Some(folder))
    }

    /// A commit on `main` of the product in `repo` with the newest copy in place. None when main
    /// has it already, or there is no such library.
    async fn take(&self, library: &str, repo: &Path, main: &str, message: &str) -> Result<Option<String>> {
        if self.package_in(repo, main, library).await.is_some() {
            return self.raise(repo, main, library, message).await;
        }
        // Moving to the package is a builder's work, which begins on main as it is.
        if self.moves_to(repo, main, library).await?.is_some() {
            return Ok(Some(main.to_owned()));
        }
        let Some(newest) = self.bring(library, repo).await? else { return Ok(None) };
        let mut tree = main.to_owned();
        for at in self.places(repo, main, library).await {
            if folder_in(repo, main, &at).await?.as_deref() != Some(&newest) {
                tree = git::with_folder(repo, &tree, &at, &newest).await?;
            }
        }
        if tree == main {
            return Ok(None);
        }
        Ok(Some(must(repo, &["commit-tree", &tree, "-p", main, "-m", message]).await?))
    }

    /// The titles of those `merged` tickets of the library, each with its merged commit, that were
    /// released after the version `had`.
    async fn news(&self, library: &str, had: &str, merged: &[(String, String)]) -> Result<Vec<String>> {
        let Some(From::Product(p, released, folder)) = self.find(library).await else { return Ok(vec![]) };
        let published = self.given(library).and_then(|g| g.release(had)?.commit_hash.clone());
        let since = match published {
            Some(commit) => Some(commit),
            None => version(p, released, &folder, had).await?,
        };
        let Some(since) = since else { return Ok(vec![]) };
        let mut titles = vec![];
        for (title, commit) in merged {
            if git::is_ancestor(&p.repo, commit, released).await? && !git::is_ancestor(&p.repo, commit, &since).await? {
                titles.push(title.clone());
            }
        }
        Ok(titles)
    }

    /// Where both sides of a join changed a copy of a library, the newer released version of it.
    async fn newer(&self, repo: &Path, ours: &str, theirs: &str) -> Result<Vec<(String, String)>> {
        let base = must(repo, &["merge-base", ours, theirs]).await?;
        let mut all = self.copies(repo, ours).await;
        all.extend(self.copies(repo, theirs).await);
        let mut taken = vec![];
        for (library, at) in all {
            let (was, a, b) = (folder_in(repo, &base, &at).await?, folder_in(repo, ours, &at).await?, folder_in(repo, theirs, &at).await?);
            let (Some(a), Some(b)) = (a, b) else { continue };
            if a == b || was.as_ref() == Some(&a) || was.as_ref() == Some(&b) {
                continue;
            }
            let newest = self.newest(&library).await?;
            let newer = if newest.as_ref() == Some(&a) {
                a
            } else if newest.as_ref() == Some(&b) {
                b
            } else {
                let Some(From::Product(p, released, folder)) = self.find(&library).await else { continue };
                let (Some(va), Some(vb)) = (version(p, released, &folder, &a).await?, version(p, released, &folder, &b).await?) else { continue };
                if git::is_ancestor(&p.repo, &va, &vb).await? { b } else { a }
            };
            taken.push((at, newer));
        }
        Ok(taken)
    }
}

/// The newest released commit of a library whose shared folder is the tree `had`.
pub(super) async fn version(p: &Known, released: &str, folder: &str, had: &str) -> Result<Option<String>> {
    for first_parent in [&["--first-parent"][..], &[]] {
        let log = must(&p.repo, &[&["log", "--format=%H"], first_parent, &[released]].concat()).await?;
        for commit in log.lines() {
            if folder_in(&p.repo, commit, folder).await?.as_deref() == Some(had) {
                return Ok(Some(commit.to_owned()));
            }
        }
    }
    Ok(None)
}

/// What the ticket says.
fn words(library: &str, product: &str, from_product: bool, titles: &[String], moves: bool) -> String {
    let news = if !titles.is_empty() {
        format!("What is new in {library}:\n{}", titles.iter().map(|t| format!("- {t}")).collect::<Vec<_>>().join("\n"))
    } else if from_product {
        format!("{library} was changed, and there is no list of what is new.")
    } else {
        format!("A newer {library} came with mandalia.")
    };
    let what = if moves {
        format!("{library} is given out as a package now. This moves {product} from its copy to the package, so that a newer version arrives by raising one number.")
    } else {
        format!("{library} has a newer version. This puts it into {product}.")
    };
    format!("{what}\n\n{news}\n\nYou do not need to do anything. If {product} does not work with it as it is, {product} is fitted to it, and until then it stays as it was.")
}

impl Engine {
    pub(crate) async fn library_name(&self, library: &str) -> Result<String> {
        Ok(self.shelf().await?.product(library).map_or_else(|| library.to_owned(), |p| p.name.clone()))
    }

    /// The titles of what a product gets with the newest version of a library.
    async fn library_news(&self, shelf: &Shelf, library: &str, had: &str) -> Result<Vec<String>> {
        let Some(p) = shelf.product(library) else { return Ok(vec![]) };
        // Not only the closed ones: the release that files an update runs before its own ticket is closed.
        let all = self.store.tickets(&Filter { product: Some(p.key.clone()), ..Filter::default() }).await?;
        let merged: Vec<(String, String)> = all.into_iter().filter(|t| t.resolution.is_none_or(|r| r == Resolution::Done)).filter_map(|t| Some((t.title, t.merged_commit?))).collect();
        shelf.news(library, had, &merged).await
    }

    /// Files and keeps up the update tickets of every product on this computer.
    pub(crate) async fn update_libraries(&self) -> Result<()> {
        let _one = self.updating.lock().await;
        let shelf = self.shelf().await?;
        let products = self.store.products().await?;
        let filed = self.filed(&products).await?;
        for act in plan(&shelf.uses().await, &filed) {
            // One that goes wrong holds up no other.
            if let Err(why) = self.keep_up(&shelf, &products, &act).await {
                eprintln!("an update of a library, {act:?}: {why:#}");
            }
        }
        Ok(())
    }

    /// Every update ticket there is, oldest first.
    pub(super) async fn filed(&self, products: &[ProductCard]) -> Result<Vec<Filed>> {
        let tickets = self.store.updates().await?;
        let undone = self.store.undone().await?;
        Ok(tickets
            .iter()
            .filter_map(|t| {
                let product = products.iter().find(|c| c.product.id == t.product_id)?.product.home().to_owned();
                Some(Filed { ticket: t.id, product, library: t.takes.clone()?, tree: t.takes_tree.clone().unwrap_or_default(), stands: stands(t, undone.contains(&t.id)) })
            })
            .collect())
    }

    /// Whether the person refused the version `tree` of a library for a product, see `refused`.
    pub(super) async fn version_refused(&self, shelf: &Shelf, product: &str, library: &str, tree: &str) -> Result<bool> {
        let filed = self.filed(&self.store.products().await?).await?;
        Ok(refused(filed.iter().filter(|f| f.product == product && f.library == library), tree, &shelf.same_as(library, tree)))
    }

    async fn keep_up(&self, shelf: &Shelf, products: &[ProductCard], act: &Act<'_>) -> Result<()> {
        let (ticket, u) = match *act {
            Act::Close(id, ends) => {
                let t = self.store.ticket(id).await?;
                self.close_update(&t, ends).await?;
                return Ok(());
            }
            Act::File(u) => (None, u),
            Act::Renew(id, u) | Act::Afresh(id, u) => (Some(id), u),
        };
        let Some(product) = products.iter().map(|c| &c.product).find(|p| p.home() == u.product) else { return Ok(()) };
        let library = shelf.product(&u.library);
        let name = library.map_or(u.library.as_str(), |l| &l.name);
        let titles = self.library_news(shelf, &u.library, since(&u.runs, &u.had)).await?;
        let body = words(name, &product.name, library.is_some(), &titles, moving(&u.had, &u.newest));
        let title = format!("Update {name} to the latest version");
        let works = format!("{} works with the newest {name} as it did before.", product.name);
        let update = Update { library: &u.library, tree: &u.newest, title: &title, body: &body, works: &works };
        let id = match ticket {
            Some(id) => {
                self.store.renew_update(id, &update).await?;
                if matches!(act, Act::Afresh(..)) {
                    self.store.start_afresh(id).await?;
                }
                id
            }
            None => self.store.add_update(product.id, &update).await?,
        };
        self.tell("tickets", Some(product.id), Some(id));
        self.nudge();
        Ok(())
    }

    /// What the version of `p` that runs has of `library`, see `Shelf::holds`.
    async fn runs_with(&self, shelf: &Shelf, p: &Product, library: &str, want: &str) -> Result<Option<String>> {
        match &self.store.product_by_id(p.id).await?.released_commit {
            Some(released) => shelf.holds(&self.repo(p.home()), released, library, want).await,
            None => Ok(None),
        }
    }

    /// Whether the version this ticket takes in is on main while the product runs with another.
    pub(crate) async fn update_landed(&self, t: &Ticket, p: &Product, library: &str) -> Result<bool> {
        let want = t.takes_tree.as_deref().unwrap_or_default();
        let shelf = self.shelf().await?;
        let had = shelf.holds(&self.repo(p.home()), "main", library, want).await?;
        Ok(had.is_some() && had == t.takes_tree && had != self.runs_with(&shelf, p, library, want).await?)
    }

    async fn close_update(&self, t: &Ticket, ends: Ends) -> Result<()> {
        let p = self.store.product_by_id(t.product_id).await?;
        let ran = match (&t.merged_commit, &p.released_commit) {
            (Some(merged), Some(released)) if ends == Ends::Runs => git::is_ancestor(&self.repo(p.home()), merged, released).await?,
            _ => false,
        };
        let name = self.library_name(t.takes.as_deref().unwrap_or_default()).await?;
        let (resolution, said) = ending(ends, ran, &name);
        self.store.comment(t.id, "mandalia", &said).await?;
        if resolution == Resolution::Dropped {
            // Not refused by the person: the version it was for may come back, and is then filed again.
            self.store.forget_update(t.id).await?;
        }
        self.store.set_status(t.id, Status::Done, Some(resolution), "mandalia").await?;
        self.tell("tickets", Some(t.product_id), Some(t.id));
        Ok(())
    }

    /// The branch of an update ticket: main with the newest copy, or main itself when the copy is
    /// in and the product does not run with it yet. None when nothing is left to do, and the
    /// ticket is then closed.
    pub(crate) async fn take_library(&self, t: &Ticket, p: &Product, library: &str) -> Result<Option<String>> {
        let _turn = self.turn(p.id).await;
        self.take_in(p).await?;
        let repo = self.repo(p.home());
        let main = must(&repo, &["rev-parse", "main"]).await?;
        let shelf = self.shelf().await?;
        let uses = shelf.used(&repo, &main).await.contains(library) || shelf.package_in(&repo, &main, library).await.is_some();
        // Asked again where the version is taken: the library may have moved since the last look.
        let newest = shelf.target(&repo, &main, library).await?.unwrap_or_default();
        let had = shelf.holds(&repo, &main, library, &newest).await?;
        let runs = self.runs_with(&shelf, p, library, &newest).await?;
        let moves = had.as_deref().is_some_and(|had| moving(had, &newest));
        let refused = self.version_refused(&shelf, p.home(), library, &newest).await?;
        let taken = if uses && !refused { shelf.take(library, &repo, &main, &format!("{}: {}", t.key, t.title)).await? } else { None };
        let has_copy = uses && had.is_some();
        let head = match begins(taken, has_copy, had != runs, refused) {
            Begins::Copy(head) => head,
            Begins::Main => main,
            Begins::Close => {
                // Otherwise main holds the newest copy and so does what runs, unless the library is gone.
                let ends = match (has_copy, shelf.find(library).await.is_some()) {
                    (true, true) if refused && had.as_deref() != Some(newest.as_str()) => Ends::Refused,
                    (true, true) => Ends::Runs,
                    _ => Ends::Nothing,
                };
                self.close_update(t, ends).await?;
                return Ok(None);
            }
        };
        let had = had.context("the copy is not there")?;
        must(&repo, &["update-ref", &format!("refs/heads/t/{}", t.key), &head]).await?;
        // A working copy of an earlier try holds the old branch.
        for name in crate::steps::names(p, t) {
            let _ = fs::remove_dir_all(self.config.data.join("work").join(p.home()).join(name)).await;
        }
        self.store.branch(t.id, &head).await?;
        let name = shelf.product(library).map_or(library, |l| &l.name);
        // A copy that is to move is still there: the ticket is for the number all the same.
        let newest = if moves { newest } else { shelf.holds(&repo, &head, library, &newest).await?.context("the copy is not there")? };
        let titles = self.library_news(&shelf, library, since(runs.as_deref().unwrap_or_default(), &had)).await?;
        let body = words(name, &p.name, shelf.product(library).is_some(), &titles, moves);
        if t.takes_tree.as_ref() != Some(&newest) {
            self.store.renew_update(t.id, &Update { library, tree: &newest, title: &t.title, body: &body, works: "" }).await?;
        }
        // Said before it has landed, and also shown when it never does.
        let summary = if titles.is_empty() { format!("{} takes in the newest {name}.", p.name) } else { format!("Newest {name}: {}.", titles.join("; ")) };
        let summary: String = summary.chars().take(500).collect();
        self.store.plain_summary(t.id, &summary).await?;
        Ok(Some(head))
    }

    /// Whether this ticket was to move a copy to a package, and the copy is to stay one after all.
    pub(crate) async fn move_is_off(&self, t: &Ticket, p: &Product, library: &str) -> Result<bool> {
        let named = t.takes_tree.as_deref().and_then(Number::parse).is_some();
        Ok(named && self.shelf().await?.target(&self.repo(p.home()), "main", library).await?.is_some_and(|now| Number::parse(&now).is_none()))
    }

    /// Why an update ticket may not stand: it went back to an older copy to pass the checks.
    pub(crate) async fn old_copy_back(&self, t: &Ticket, p: &Product, head: &str) -> Result<Option<String>> {
        let (Some(library), Some(tree)) = (&t.takes, &self.store.ticket(t.id).await?.takes_tree) else { return Ok(None) };
        let repo = self.repo(p.home());
        let shelf = self.shelf().await?;
        if let Some(want) = Number::parse(tree) {
            let has = shelf.package_in(&repo, head, library).await.is_some_and(|h| Number::parse(&h.number) >= Some(want));
            let name = self.library_name(library).await?;
            return Ok((!has).then(|| format!("{name} {tree} is not used as a package here. Name that version in package.json and use it from node_modules; never copy it into the product.")));
        }
        let newest = shelf.newest(library).await?;
        if shelf.copy_in(&repo, head, library, tree).await?.as_ref() == Some(tree) || shelf.copy_in(&repo, head, library, newest.as_deref().unwrap_or_default()).await? == newest {
            return Ok(None);
        }
        let at = shelf.places(&repo, head, library).await.join(" and ");
        Ok(Some(format!("{at} is not the newer copy this ticket takes in. Put /in/libraries/{library} there and change how the product uses it instead.")))
    }

    /// For the builder of an update ticket whose checks failed: what changed in the library.
    pub(crate) async fn library_change(&self, a: &Attempt, p: &Product, library: &str, work: &Path) -> Result<String> {
        let (repo, shelf) = (self.repo(p.home()), self.shelf().await?);
        if let Some(brief) = shelf.move_brief(library, work).await {
            return Ok(brief);
        }
        let package = shelf.package_in(work, "HEAD", library).await;
        let at = match &package {
            Some(had) => format!("node_modules/{}, at the version package.json names,", had.name),
            None => shelf.places(work, "HEAD", library).await.join(" and "),
        };
        let new = shelf.holds(work, "HEAD", library, "").await?;
        // From the copy that runs: main may hold the new one already, and would show nothing.
        let want = new.as_deref().unwrap_or_default();
        let had = self.runs_with(&shelf, p, library, want).await?.or(shelf.holds(&repo, "main", library, want).await?);
        if let (Some(had), Some(new)) = (had, new) {
            // Between two numbers, the library's own repository says what changed.
            let tree = |n: &str| shelf.given(library).and_then(|g| g.release(n)?.package_tree.clone());
            let diff = match (tree(&had), tree(&new), shelf.product(library)) {
                (Some(had), Some(new), Some(l)) => must(&l.repo, &["diff", &had, &new]).await?,
                _ if package.is_none() => must(work, &["diff", &had, &new]).await?,
                _ => String::new(),
            };
            self.put(a, "library-change.diff", tail(&diff, 200_000)).await?;
        }
        Ok(brief::fill(brief::UPDATE, &[("library", library), ("copy", &at)]))
    }

    pub(crate) async fn newer_copies(&self, repo: &Path, ours: &str, theirs: &str) -> Result<Vec<(String, String)>> {
        self.shelf().await?.newer(repo, ours, theirs).await
    }
}

#[cfg(test)]
mod tests {
    use super::super::packaged::Given;
    use super::super::tests::{USES_PETAL, add, commit, file, release, shelf};
    use super::*;
    use domain::StepKind;
    use domain::ladder::{Next, Past, next_update};

    /// Petal at "one", and these products with a copy of it.
    async fn petal(name: &str, users: &[&str]) -> (std::path::PathBuf, Shelf) {
        let (base, mut shelf) = shelf(name).await;
        add(&base, &mut shelf, "petal", r#""shares":"petal","#, &[("petal/a.ts", "one")]).await;
        for user in users {
            add(&base, &mut shelf, user, USES_PETAL, &[("vendor/petal/a.ts", "one")]).await;
        }
        (base, shelf)
    }

    fn repo(shelf: &Shelf, slug: &str) -> std::path::PathBuf {
        shelf.product(slug).unwrap().repo.clone()
    }

    /// mandalia keeps its copies where a new product and its pages need them and names none: its
    /// update ticket brings them all, and a change made there is refused.
    #[tokio::test]
    async fn mandalias_own_copies_are_kept_up_to_date_together() {
        let (base, mut shelf) = petal("own", &[]).await;
        let copies = [("release/auto.mjs", ""), ("template/vendor/petal/a.ts", "one"), ("web/vendor/petal/a.ts", "one")];
        add(&base, &mut shelf, "mandalia", "", &copies).await;
        // Without release/auto.mjs a folder of this name is nothing to do with libraries.
        add(&base, &mut shelf, "shop", "", &copies[1..]).await;
        assert_eq!(sweep(&shelf, &[]).await, [""; 0]);
        new_petal(&mut shelf, "petal/a.ts", "two").await;
        assert_eq!(sweep(&shelf, &[]).await, ["file mandalia"]);

        let repo = repo(&shelf, "mandalia");
        let head = shelf.take("petal", &repo, "main", "MDL-1").await.unwrap().unwrap();
        for at in ["template/vendor/petal/a.ts", "web/vendor/petal/a.ts"] {
            assert_eq!(must(&repo, &["show", &format!("{head}:{at}")]).await.unwrap(), "two");
        }
        assert!(must(&repo, &["cat-file", "-e", &format!("{head}:vendor")]).await.is_err());
        must(&repo, &["merge", "-q", "--ff-only", &head]).await.unwrap();
        assert_eq!(shelf.take("petal", &repo, "main", "MDL-2").await.unwrap(), None);

        let said = super::super::tests::said(&shelf, "mandalia", "", &[("web/vendor/petal/a.ts", "mine")]).await;
        assert!(said.is_some_and(|w| w.starts_with("web/vendor/petal is not the same as any released version")));
        let _ = fs::remove_dir_all(base).await;
    }

    /// A new version of Petal, and its commit.
    async fn new_petal(shelf: &mut Shelf, path: &str, text: &str) -> String {
        let made = commit(&repo(shelf, "petal"), &[(path, text)]).await;
        release(shelf, "petal", &made).await;
        made
    }

    /// What the sweep would do, in words.
    async fn sweep(shelf: &Shelf, filed: &[Filed]) -> Vec<String> {
        let uses = shelf.uses().await;
        let mut said: Vec<String> = plan(&uses, filed)
            .iter()
            .map(|a| match a {
                Act::File(u) => format!("file {}", u.product),
                Act::Renew(t, _) => format!("renew {t}"),
                Act::Afresh(t, _) => format!("afresh {t}"),
                Act::Close(t, Ends::Refused) => format!("close {t}, refused"),
                Act::Close(t, _) => format!("close {t}"),
            })
            .collect();
        said.sort();
        said
    }

    async fn filed(shelf: &Shelf, ticket: i64, product: &str, stands: Stands) -> Filed {
        Filed { ticket, product: product.into(), library: "petal".into(), tree: shelf.newest("petal").await.unwrap().unwrap(), stands }
    }

    /// The update of `product` lands on its main, as its ticket would do it.
    async fn land(shelf: &mut Shelf, product: &str) {
        let at = repo(shelf, product);
        let head = shelf.take("petal", &at, "main", "Take in the newest Petal").await.unwrap().unwrap();
        must(&at, &["reset", "-q", "--hard", &head]).await.unwrap();
        release(shelf, product, &head).await;
    }

    /// The same, but the version with it is not released: it has not started yet, or did not.
    async fn merge_only(shelf: &mut Shelf, product: &str) {
        let at = repo(shelf, product);
        let head = shelf.take("petal", &at, "main", "Take in the newest Petal").await.unwrap().unwrap();
        must(&at, &["reset", "-q", "--hard", &head]).await.unwrap();
        shelf.products.iter_mut().find(|p| p.slug == product).unwrap().main = Some(head);
    }

    async fn copy(shelf: &Shelf, product: &str, commit: &str) -> String {
        must(&repo(shelf, product), &["show", &format!("{commit}:vendor/petal/a.ts")]).await.unwrap()
    }

    async fn refusal(shelf: &Shelf, product: &str, commit: &str) -> Option<String> {
        let manifest = crate::manifest::read(&file(USES_PETAL)).unwrap();
        shelf.refusal(product, &repo(shelf, product), commit, &manifest).await.unwrap()
    }

    fn past(kind: StepKind, outcome: domain::Outcome) -> Past {
        Past { kind, outcome, fingerprint: None }
    }

    #[tokio::test]
    async fn a_library_change_reaches_every_product_without_claude() {
        let (base, mut shelf) = petal("reaches", &["shop", "mandalia"]).await;
        add(&base, &mut shelf, "plain", "", &[]).await;
        let first = shelf.product("petal").unwrap().released.clone().unwrap();
        // Work on the library that leaves the shared folder alone brings nothing.
        new_petal(&mut shelf, "page.ts", "its own page").await;
        assert!(sweep(&shelf, &[]).await.is_empty());
        let second = new_petal(&mut shelf, "petal/a.ts", "two").await;
        assert_eq!(sweep(&shelf, &[]).await, ["file mandalia", "file shop"]);

        for product in ["shop", "mandalia"] {
            let at = repo(&shelf, product);
            let head = shelf.take("petal", &at, "main", "Take in the newest Petal").await.unwrap().unwrap();
            assert_eq!((copy(&shelf, product, &head).await, copy(&shelf, product, "main").await), ("two".into(), "one".into()));
            assert_eq!(refusal(&shelf, product, &head).await, None);
            assert_eq!(must(&at, &["diff", "--name-only", "main", &head]).await.unwrap(), "vendor/petal/a.ts");
        }

        // mandalia's repositories have no working copy.
        let bare = base.join("bare");
        must(&base, &["clone", "-q", "--bare", repo(&shelf, "shop").to_str().unwrap(), bare.to_str().unwrap()]).await.unwrap();
        let head = shelf.take("petal", &bare, "main", "Take in the newest Petal").await.unwrap().unwrap();
        assert_eq!(must(&bare, &["diff", "--name-only", "main", &head]).await.unwrap(), "vendor/petal/a.ts");

        let mut done = vec![];
        for (kind, then) in [(None, Next::Check), (Some(StepKind::Check), Next::Merge), (Some(StepKind::Merge), Next::Release), (Some(StepKind::Release), Next::Finished)] {
            done.extend(kind.map(|k| past(k, domain::Outcome::Ok)));
            assert_eq!(next_update(&done, 0, false), then);
        }
        assert!(done.iter().all(|p| !p.kind.uses_claude()));

        let tickets = [("Petal starts".to_owned(), first), ("Rounder corners".to_owned(), second)];
        let had = shelf.uses().await.into_iter().find(|u| u.product == "shop").unwrap().had;
        let titles = shelf.news("petal", &had, &tickets).await.unwrap();
        assert_eq!(titles, ["Rounder corners"]);
        let said = words("Petal", "Shop", true, &titles, false);
        assert!(said.contains("What is new in Petal:\n- Rounder corners"), "{said}");

        // A library that came with mandalia moves when mandalia is updated.
        super::super::tests::write(&shelf.template.join("vendor/kit/k.ts"), "came").await;
        add(&base, &mut shelf, "tool", r#""libraries":["kit"],"#, &[("vendor/kit/k.ts", "came")]).await;
        super::super::tests::write(&shelf.template.join("vendor/kit/k.ts"), "newer").await;
        assert!(sweep(&shelf, &[]).await.contains(&"file tool".to_owned()));
        let head = shelf.take("kit", &repo(&shelf, "tool"), "main", "Take in the newest kit").await.unwrap().unwrap();
        assert_eq!(must(&repo(&shelf, "tool"), &["show", &format!("{head}:vendor/kit/k.ts")]).await.unwrap(), "newer");
        fs::remove_dir_all(base).await.unwrap();
    }

    #[tokio::test]
    async fn one_product_that_does_not_fit_holds_up_no_other() {
        let (base, mut shelf) = petal("unfit", &["shop", "blog"]).await;
        new_petal(&mut shelf, "petal/a.ts", "two").await;
        assert_eq!(sweep(&shelf, &[]).await, ["file blog", "file shop"]);

        // Its checks fail: Claude fits the product to it, without a troubleshooter rewriting the
        // ticket, and gives up in the end.
        let mut done = vec![past(StepKind::Check, domain::Outcome::Work)];
        for _ in 0..10 {
            match next_update(&done, 0, done.len() > 1) {
                Next::Build { .. } => done.push(past(StepKind::Build, domain::Outcome::Ok)),
                Next::Check => done.push(past(StepKind::Check, domain::Outcome::Work)),
                Next::GiveUp => break,
                other @ (Next::Review | Next::Merge | Next::Release | Next::Diagnose | Next::Finished) => panic!("{other:?}"),
            }
        }
        assert_eq!(next_update(&done, 0, true), Next::GiveUp);

        // The other one gets it, while this one stays on its copy, which still passes.
        let set_aside = filed(&shelf, 1, "shop", Stands::SetAside).await;
        land(&mut shelf, "blog").await;
        let landed = filed(&shelf, 2, "blog", Stands::Finished).await;
        assert!(sweep(&shelf, &[set_aside, landed]).await.is_empty());
        assert_eq!(copy(&shelf, "shop", "main").await, "one");
        assert_eq!(refusal(&shelf, "shop", "main").await, None);

        // A newer version starts it afresh.
        let filed = [filed(&shelf, 1, "shop", Stands::SetAside).await, filed(&shelf, 2, "blog", Stands::Finished).await];
        new_petal(&mut shelf, "petal/a.ts", "three").await;
        assert_eq!(sweep(&shelf, &filed).await, ["afresh 1", "file blog"]);
        fs::remove_dir_all(base).await.unwrap();
    }

    #[tokio::test]
    async fn library_changes_in_a_row_become_one_update() {
        let (base, mut shelf) = petal("row", &["shop"]).await;
        new_petal(&mut shelf, "petal/a.ts", "two").await;
        assert_eq!(sweep(&shelf, &[]).await, ["file shop"]);
        let waiting = filed(&shelf, 1, "shop", Stands::Waiting).await;
        assert!(sweep(&shelf, std::slice::from_ref(&waiting)).await.is_empty());
        for text in ["three", "four"] {
            new_petal(&mut shelf, "petal/a.ts", text).await;
            assert_eq!(sweep(&shelf, std::slice::from_ref(&waiting)).await, ["renew 1"]);
        }
        // Under way it is left alone, and one the person reopened beside it goes.
        let under_way = Filed { stands: Stands::UnderWay, ..waiting };
        let reopened = filed(&shelf, 2, "shop", Stands::Waiting).await;
        assert_eq!(sweep(&shelf, &[under_way, reopened]).await, ["close 2"]);

        // It takes the newest at the moment it starts, not the one it was filed for.
        land(&mut shelf, "shop").await;
        assert_eq!(copy(&shelf, "shop", "main").await, "four");
        let closed = filed(&shelf, 1, "shop", Stands::Finished).await;
        assert!(sweep(&shelf, std::slice::from_ref(&closed)).await.is_empty());
        // One that waits while the product got the version some other way has nothing left to do.
        let left = filed(&shelf, 3, "shop", Stands::Waiting).await;
        assert_eq!(sweep(&shelf, &[left]).await, ["close 3"]);
        new_petal(&mut shelf, "petal/a.ts", "five").await;
        assert_eq!(sweep(&shelf, &[closed]).await, ["file shop"]);
        // Dropped by the person: not filed again for the same version.
        let dropped = filed(&shelf, 4, "shop", Stands::Refused).await;
        assert!(sweep(&shelf, &[dropped]).await.is_empty());

        // Undone before the update started, then brought back: the ticket mandalia closed itself
        // does not count, and the one the person dropped before it still does.
        new_petal(&mut shelf, "petal/a.ts", "six").await;
        let dropped = filed(&shelf, 5, "shop", Stands::Refused).await;
        new_petal(&mut shelf, "petal/a.ts", "seven").await;
        let waiting = filed(&shelf, 6, "shop", Stands::Waiting).await;
        new_petal(&mut shelf, "petal/a.ts", "four").await;
        assert_eq!(sweep(&shelf, std::slice::from_ref(&waiting)).await, ["close 6"]);
        let withdrawn = [dropped, Filed { tree: String::new(), stands: Stands::Finished, ..waiting }];
        new_petal(&mut shelf, "petal/a.ts", "seven").await;
        assert_eq!(sweep(&shelf, &withdrawn).await, ["file shop"]);
        new_petal(&mut shelf, "petal/a.ts", "six").await;
        assert!(sweep(&shelf, &withdrawn).await.is_empty());
        fs::remove_dir_all(base).await.unwrap();
    }

    /// Main having the copy is not the product having it: between the merge and a release that
    /// starts, the ticket is the only thing that still knows.
    #[tokio::test]
    async fn an_update_is_done_only_once_it_runs() {
        let (base, mut shelf) = petal("runs", &["shop"]).await;
        let first = shelf.product("petal").unwrap().released.clone().unwrap();
        let second = new_petal(&mut shelf, "petal/a.ts", "two").await;
        merge_only(&mut shelf, "shop").await;
        let u = shelf.uses().await.remove(0);
        assert_eq!((u.state, u.landed()), (CopyState::Newest, true));
        assert_eq!((copy(&shelf, "shop", "main").await, copy(&shelf, "shop", shelf.product("shop").unwrap().released.as_ref().unwrap()).await), ("two".into(), "one".into()));

        // It stays open, set aside with its reason or not.
        for stands in [Stands::SetAside, Stands::Held, Stands::Waiting, Stands::UnderWay] {
            assert!(sweep(&shelf, &[filed(&shelf, 1, "shop", stands).await]).await.is_empty(), "{stands:?}");
        }
        let said = set_aside("Petal", true, "\n\nThe last problem was:\nIt fell over.");
        for words in ["The newest Petal is in, but the version with it does not start.", "The version before it goes on running.", "It fell over.", "A newer Petal tries again", "To do"] {
            assert!(said.contains(words), "{said}");
        }
        assert!(set_aside("Petal", false, "").contains("stays on the version it has"));

        // Started again there is nothing to take, and it goes on from main itself instead of closing.
        assert_eq!(shelf.take("petal", &repo(&shelf, "shop"), "main", "Take in the newest Petal").await.unwrap(), None);
        assert_eq!(begins(None, true, u.landed(), false), Begins::Main);
        assert_eq!(begins(None, true, false, false), Begins::Close);
        assert_eq!(begins(None, false, true, false), Begins::Close);
        assert_eq!(begins(Some("c".into()), true, true, false), Begins::Copy("c".into()));
        assert_eq!(begins(Some("c".into()), false, false, false), Begins::Close);

        // What is new is told from the copy that runs, so the list is not lost with the restart.
        let tickets = [("Petal starts".to_owned(), first), ("Rounder corners".to_owned(), second)];
        assert_eq!(shelf.news("petal", since(&u.runs, &u.had), &tickets).await.unwrap(), ["Rounder corners"]);
        assert!(shelf.news("petal", &u.had, &tickets).await.unwrap().is_empty());
        assert_eq!(since("", "had"), "had");

        // The library is removed: nothing is asked of it, and the ticket still stays.
        let aside = filed(&shelf, 1, "shop", Stands::SetAside).await;
        let at = shelf.products.iter().position(|p| p.slug == "petal").unwrap();
        let library = shelf.products.remove(at);
        assert!(sweep(&shelf, std::slice::from_ref(&aside)).await.is_empty());
        shelf.products.push(library);

        // A newer version starts it afresh all the same.
        new_petal(&mut shelf, "petal/a.ts", "three").await;
        assert_eq!(sweep(&shelf, std::slice::from_ref(&aside)).await, ["afresh 1"]);

        // Only once the product runs with the newest copy is it closed, and as done.
        land(&mut shelf, "shop").await;
        assert_eq!(sweep(&shelf, &[filed(&shelf, 1, "shop", Stands::SetAside).await]).await, ["close 1"]);
        assert_eq!(ending(Ends::Runs, true, "Petal"), (Resolution::Done, "The product now runs with the newest Petal.".to_owned()));
        assert_eq!(ending(Ends::Runs, false, "Petal").0, Resolution::Dropped);
        assert_eq!(ending(Ends::Nothing, true, "Petal").0, Resolution::Dropped);
        fs::remove_dir_all(base).await.unwrap();
    }

    /// A closed ticket that names a version does not mean the version was dealt with for good.
    #[tokio::test]
    async fn only_the_person_can_refuse_a_version() {
        let (base, mut shelf) = petal("refuse", &["shop"]).await;
        new_petal(&mut shelf, "petal/a.ts", "two").await;
        land(&mut shelf, "shop").await;
        let landed = filed(&shelf, 1, "shop", Stands::Finished).await;
        // The library undoes it. The product gets the old copy back through other work, and the
        // ticket for that is closed by mandalia, which forgets its version.
        new_petal(&mut shelf, "petal/a.ts", "one").await;
        assert_eq!(sweep(&shelf, std::slice::from_ref(&landed)).await, ["file shop"]);
        let back = filed(&shelf, 2, "shop", Stands::Waiting).await;
        land(&mut shelf, "shop").await;
        assert_eq!(copy(&shelf, "shop", "main").await, "one");
        let both = [landed, back];
        assert_eq!(sweep(&shelf, &both).await, ["close 2"]);
        let [landed, back] = both;
        let forgotten = Filed { tree: String::new(), stands: Stands::Finished, ..back };

        // It comes back: the ticket that once landed it names it, and says nothing about now.
        new_petal(&mut shelf, "petal/a.ts", "two").await;
        let before = [landed, forgotten];
        assert_eq!(sweep(&shelf, &before).await, ["file shop"]);
        // Had the person dropped or undone that update, it would not be filed again,
        let [landed, forgotten] = before;
        let not_wanted = [Filed { stands: Stands::Refused, ..landed }, forgotten];
        assert!(sweep(&shelf, &not_wanted).await.is_empty());
        // but a version they did not refuse is.
        new_petal(&mut shelf, "petal/a.ts", "three").await;
        assert_eq!(sweep(&shelf, &not_wanted).await, ["file shop"]);

        // Refused: dropped while it still names its version, or taken back by a ticket that stands.
        let (dropped, done) = (Some(Resolution::Dropped), Some(Resolution::Done));
        assert_eq!(closed(dropped, true, false), Stands::Refused);
        assert_eq!(closed(done, true, true), Stands::Refused);
        assert_eq!(closed(dropped, false, false), Stands::Finished, "mandalia closed it itself");
        assert_eq!(closed(done, true, false), Stands::Finished);

        // The refusal holds whatever else is open. "four" is refused, "five" gets its ticket, and
        // before that lands the library goes back to "four".
        new_petal(&mut shelf, "petal/a.ts", "four").await;
        let no = filed(&shelf, 3, "shop", Stands::Refused).await;
        assert!(sweep(&shelf, std::slice::from_ref(&no)).await.is_empty());
        new_petal(&mut shelf, "petal/a.ts", "five").await;
        assert_eq!(sweep(&shelf, std::slice::from_ref(&no)).await, ["file shop"]);
        let five = shelf.newest("petal").await.unwrap().unwrap();
        new_petal(&mut shelf, "petal/a.ts", "four").await;
        let four = shelf.newest("petal").await.unwrap().unwrap();
        let open = |stands| Filed { ticket: 4, product: "shop".into(), library: "petal".into(), tree: five.clone(), stands };
        for stands in [Stands::Waiting, Stands::Held, Stands::SetAside] {
            assert_eq!(sweep(&shelf, &[filed(&shelf, 3, "shop", Stands::Refused).await, open(stands)]).await, ["close 4, refused"], "{stands:?}");
        }
        // One under way is not disturbed, and is not given the refused version either.
        let both = [no, open(Stands::UnderWay)];
        assert!(sweep(&shelf, &both).await.is_empty());
        // At the moment a ticket starts it is asked again: the commit with "four" is there to
        // take, and is not taken.
        assert!(refused(both.iter(), &four, &[]) && !refused(both.iter(), &five, &[]) && !refused(both.iter(), "", &[]));
        let taken = shelf.take("petal", &repo(&shelf, "shop"), "main", "Take in the newest Petal").await.unwrap();
        assert!(taken.is_some());
        assert_eq!(begins(taken.clone(), true, false, true), Begins::Close);
        assert_eq!(begins(taken, true, true, true), Begins::Main, "what main has and does not run yet still goes on");
        assert_eq!(copy(&shelf, "shop", "main").await, "one");
        let (how, said) = ending(Ends::Refused, false, "Petal");
        assert!(how == Resolution::Dropped && said.contains("a version you did not want here"), "{said}");
        // The copy of "five" is on main and its version did not start: the ticket stays, and
        // is neither renewed nor started afresh for the refused version.
        let [no, _] = both;
        new_petal(&mut shelf, "petal/a.ts", "five").await;
        merge_only(&mut shelf, "shop").await;
        new_petal(&mut shelf, "petal/a.ts", "four").await;
        for stands in [Stands::Waiting, Stands::Held, Stands::SetAside] {
            assert!(sweep(&shelf, &[filed(&shelf, 3, "shop", Stands::Refused).await, open(stands)]).await.is_empty(), "{stands:?}");
        }
        // A later ticket that put the same version in after all is the person's newer word.
        let again = [no, filed(&shelf, 5, "shop", Stands::Finished).await];
        assert!(!refused(again.iter(), &four, &[]));
        fs::remove_dir_all(base).await.unwrap();
    }

    /// What a package.json and its lock file say of Petal at `number`, as npm writes them.
    fn package(number: &str) -> (String, String) {
        let at = format!("https://github.com/ww/petal/releases/download/v{number}/petal-{number}.tgz");
        let sum = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, [sum(number); 32]);
        let package = format!("{{\n  \"name\": \"a\",\n  \"version\": \"1.0.0\",\n  \"dependencies\": {{\n    \"petal\": \"{at}\",\n    \"react\": \"19.0.0\"\n  }}\n}}\n");
        let lock = format!(
            "{{\n  \"packages\": {{\n    \"\": {{\n      \"version\": \"1.0.0\",\n      \"dependencies\": {{\n        \"petal\": \"{at}\"\n      }}\n    }},\n    \"node_modules/petal\": {{\n      \"version\": \"{number}\",\n      \"resolved\": \"{at}\",\n      \"integrity\": \"sha256-{sum}\",\n      \"peerDependencies\": {{\n        \"react\": \"^19.0.0\"\n      }}\n    }}\n  }}\n}}\n"
        );
        (package, lock)
    }

    fn sum(number: &str) -> u8 {
        number.bytes().fold(0, u8::wrapping_add)
    }

    /// Petal publishes `number`.
    async fn publish(shelf: &mut Shelf, number: &str) {
        commit(&repo(shelf, "petal"), &[("petal/package.json", r#"{"name":"petal"}"#)]).await;
        let made = new_petal(shelf, "petal/a.ts", number).await;
        let tree = folder_in(&repo(shelf, "petal"), &made, "petal").await.unwrap();
        let release = store::Release {
            id: 0,
            product_id: 0,
            name: number.into(),
            description: String::new(),
            notes: String::new(),
            released_at: None,
            due_on: None,
            commit_hash: Some(made),
            package_only: true,
            package_tree: tree,
            package_sha256: Some(format!("{:02x}", sum(number)).repeat(32)),
            package_sent_at: Some(chrono::Utc::now()),
            package_repo: None,
            package_also: false,
            tickets: 0,
        };
        let at = shelf.products.iter_mut().find(|p| p.slug == "petal").unwrap();
        at.given.get_or_insert_with(|| Given { repo: "ww/petal".into(), out: vec![], on: true, coming: vec![] }).out.insert(0, release);
    }

    /// A released product with Petal's package at `number`.
    async fn with_package(base: &std::path::Path, shelf: &mut Shelf, slug: &str, number: &str) {
        let (json, lock) = package(number);
        add(base, shelf, slug, "", &[("package.json", &json), ("package-lock.json", &lock)]).await;
    }

    /// The package.json of `product` at `number` is on main, and released when `runs`.
    async fn set_package(shelf: &mut Shelf, product: &str, number: &str, runs: bool) {
        let (json, lock) = package(number);
        let at = repo(shelf, product);
        let head = commit(&at, &[("package.json", &json), ("package-lock.json", &lock)]).await;
        if runs {
            release(shelf, product, &head).await;
        } else {
            shelf.products.iter_mut().find(|p| p.slug == product).unwrap().main = Some(head);
        }
    }

    /// What the pages say of a product's Petal: the state, the number, and how many it is behind.
    async fn said(shelf: &Shelf, product: &str) -> (CopyState, String, Option<u32>) {
        let shown = shelf.shown(shelf.product(product).unwrap(), "petal").await.unwrap().unwrap();
        let key = &shelf.product(product).unwrap().key;
        let listed = shelf.page("petal").await.unwrap().used_by.into_iter().find(|u| &u.key == key).unwrap();
        assert_eq!((listed.copy, &listed.version), (shown.copy, &shown.version));
        (shown.copy, shown.version.unwrap_or_default(), shown.numbered.map(|n| n.behind))
    }

    #[tokio::test]
    async fn a_new_version_of_a_library_reaches_two_products_by_itself_one_that_does_not_fit_stays_on_its_version_and_says_so() {
        let (base, mut shelf) = petal("two", &[]).await;
        publish(&mut shelf, "0.1.0").await;
        for product in ["shop", "blog"] {
            with_package(&base, &mut shelf, product, "0.1.0").await;
        }
        assert!(sweep(&shelf, &[]).await.is_empty());
        publish(&mut shelf, "0.2.0").await;
        assert_eq!(sweep(&shelf, &[]).await, ["file blog", "file shop"]);
        for product in ["shop", "blog"] {
            // The exact version and its checksum, and nothing else.
            let at = repo(&shelf, product);
            let head = shelf.take("petal", &at, "main", "Take in the newest Petal").await.unwrap().unwrap();
            let show = async |file: &str| crate::git::git(&at, &["show", &format!("{head}:{file}")]).await.unwrap().stdout;
            assert_eq!((show("package.json").await, show("package-lock.json").await), package("0.2.0"));
            assert_eq!(must(&at, &["diff", "--name-only", "main", &head]).await.unwrap(), "package-lock.json\npackage.json");
            let manifest = crate::manifest::read(&file("")).unwrap();
            assert_eq!(shelf.refusal(product, &at, &head, &manifest).await.unwrap(), None);
        }

        // Shop fits. Blog's checks fail, and so does every try to fit it.
        set_package(&mut shelf, "shop", "0.2.0", true).await;
        let done = [past(StepKind::Check, domain::Outcome::Work), past(StepKind::Build, domain::Outcome::Ok)];
        assert!(matches!(next_update(&done[..1], 0, false), Next::Build { .. }));
        assert!(set_aside("Petal", false, "").contains("does not fit here yet, so this is set aside. The product stays on the version it has"));
        let at = shelf.product("blog").unwrap();
        assert_eq!(shelf.package_in(&at.repo, "main", "petal").await.unwrap().number, "0.1.0");
        assert_eq!(said(&shelf, "blog").await, (CopyState::Older, "0.1.0".into(), Some(1)));
        let aside = Filed { ticket: 7, product: "blog".into(), library: "petal".into(), tree: "0.2.0".into(), stands: Stands::SetAside };
        assert_eq!(why([&aside].into_iter(), "0.2.0", &[], false), (Some("the newest one does not fit here yet"), Some(7)));
        assert_eq!(said(&shelf, "shop").await, (CopyState::Newest, "0.2.0".into(), Some(0)));

        // The next number is tried again, from where each one is.
        publish(&mut shelf, "0.3.0").await;
        assert_eq!(sweep(&shelf, std::slice::from_ref(&aside)).await, ["afresh 7", "file shop"]);
        assert_eq!(said(&shelf, "blog").await.2, Some(2));
        fs::remove_dir_all(base).await.unwrap();
    }

    #[tokio::test]
    async fn a_copy_of_a_published_library_is_moved_by_its_one_ticket() {
        let (base, mut shelf) = petal("moves", &["shop"]).await;
        add(&base, &mut shelf, "mandalia", USES_PETAL, &[("release/auto.mjs", ""), ("template/vendor/petal/a.ts", "one"), ("web/vendor/petal/a.ts", "one")]).await;
        publish(&mut shelf, "0.1.0").await;
        // mandalia's own copies stay copies.
        assert_eq!(sweep(&shelf, &[]).await, ["file mandalia", "file shop"]);
        let at = repo(&shelf, "shop");
        assert_eq!(shelf.moves_to(&at, "main", "petal").await.unwrap().unwrap().name, "0.1.0");
        // Nothing is put in: a builder moves it, from main as it is, and is told how.
        assert_eq!(shelf.take("petal", &at, "main", "Take in the newest Petal").await.unwrap(), Some("main".into()));
        let brief = shelf.move_brief("petal", &at).await.unwrap();
        for words in ["npm install --save-exact https://github.com/ww/petal/releases/download/v0.1.0/petal-0.1.0.tgz", "npx petal-move", "Never copy the package"] {
            assert!(brief.contains(words), "{brief}");
        }
        let waiting = Filed { ticket: 1, product: "shop".into(), library: "petal".into(), tree: "0.1.0".into(), stands: Stands::Waiting };
        let own = Filed { ticket: 2, product: "mandalia".into(), library: "petal".into(), tree: shelf.newest("petal").await.unwrap().unwrap(), stands: Stands::Waiting };
        let both = [waiting, own];
        assert!(sweep(&shelf, &both).await.is_empty());
        publish(&mut shelf, "0.2.0").await;
        assert_eq!(sweep(&shelf, &both).await, ["renew 1", "renew 2"]);
        // Dropped by the person: not offered again until there is another number.
        let [waiting, own] = both;
        let no = [Filed { tree: "0.2.0".into(), stands: Stands::Refused, ..waiting }, own];
        assert_eq!(sweep(&shelf, &no).await, ["renew 2"]);

        // Merged is not running: main has the package and the product still runs its copy.
        let (json, _) = package("0.2.0");
        fs::remove_dir_all(at.join("vendor")).await.unwrap();
        let head = commit(&at, &[("package.json", &json), ("mandalia.json", &file(""))]).await;
        shelf.products.iter_mut().find(|p| p.slug == "shop").unwrap().main = Some(head.clone());
        let u = shelf.uses().await.into_iter().find(|u| u.product == "shop").unwrap();
        assert_eq!((u.state, u.had.as_str(), u.landed()), (CopyState::Newest, "0.2.0", true));
        let (state, _, behind) = said(&shelf, "shop").await;
        assert_eq!((state, behind), (CopyState::Older, None), "what runs is the copy, and nothing is wrong with it");
        // Never released: main is all there is to go by.
        let (json, lock) = package("0.2.0");
        add(&base, &mut shelf, "new", "", &[("package.json", &json), ("package-lock.json", &lock)]).await;
        shelf.products.iter_mut().find(|p| p.slug == "new").unwrap().released = None;
        assert_eq!(said(&shelf, "new").await, (CopyState::Newest, "0.2.0".into(), Some(0)));
        shelf.products.retain(|p| p.slug != "new");
        release(&mut shelf, "shop", &head).await;
        let done = Filed { ticket: 1, product: "shop".into(), library: "petal".into(), tree: "0.2.0".into(), stands: Stands::SetAside };
        assert_eq!(sweep(&shelf, &[done]).await, ["close 1", "file mandalia"]);

        // A copy whose content was refused is not brought back as a number.
        add(&base, &mut shelf, "tool", USES_PETAL, &[("vendor/petal/a.ts", "one")]).await;
        let tree = shelf.given("petal").unwrap().out[0].package_tree.clone().unwrap();
        let refused_copy = [Filed { ticket: 3, product: "tool".into(), library: "petal".into(), tree, stands: Stands::Refused }];
        assert!(plan(&shelf.uses().await, &refused_copy).iter().all(|a| !matches!(a, Act::File(u) if u.product == "tool")));

        // Nor is a refused number's content under a newer one, when the library goes back to it.
        with_package(&base, &mut shelf, "cart", "0.1.0").await;
        let no = [Filed { ticket: 4, product: "cart".into(), library: "petal".into(), tree: "0.2.0".into(), stands: Stands::Refused }];
        publish(&mut shelf, "0.3.0").await;
        publish(&mut shelf, "0.4.0").await;
        let given = shelf.products.iter_mut().find(|p| p.slug == "petal").unwrap().given.as_mut().unwrap();
        given.out[0].package_tree = given.release("0.2.0").unwrap().package_tree.clone();
        assert!(plan(&shelf.uses().await, &no).iter().all(|a| !matches!(a, Act::File(u) if u.product == "cart")));
        // The one question every way in asks, so a ticket that waits already does not take it either.
        assert!(refused(no.iter(), "0.4.0", &shelf.same_as("petal", "0.4.0")));
        assert!(!refused(no.iter(), "0.3.0", &shelf.same_as("petal", "0.3.0")));
        fs::remove_dir_all(base).await.unwrap();
    }

    /// The uses the shelf finds for a package, one of each kind a row can have: the library's
    /// newest number is 0.2.0.
    async fn packaged() -> (std::path::PathBuf, Vec<((CopyState, bool), Use)>) {
        let (base, mut shelf) = petal("table", &[]).await;
        for number in ["0.0.9", "0.1.0", "0.2.0"] {
            publish(&mut shelf, number).await;
        }
        let kinds = [(CopyState::Older, "0.1.0", "0.0.9"), (CopyState::Newest, "0.2.0", "0.1.0")];
        for (state, has, before) in kinds {
            for landed in [false, true] {
                let product = format!("{state:?}{landed}").to_lowercase();
                with_package(&base, &mut shelf, &product, if landed { before } else { has }).await;
                if landed {
                    set_package(&mut shelf, &product, has, false).await;
                }
            }
        }
        let mut found: Vec<((CopyState, bool), Use)> = shelf.uses().await.into_iter().map(|u| ((u.state, u.landed()), u)).collect();
        // The library is removed: only what is merged and does not run yet still says it uses it.
        shelf.products.retain(|p| p.slug != "petal");
        let gone = shelf.uses().await.into_iter().find(|u| u.product == "oldertrue").unwrap();
        found.push(((gone.state, gone.landed()), gone));
        let gone = shelf.uses().await.into_iter().find(|u| u.product == "olderfalse").unwrap();
        found.push(((gone.state, gone.landed()), gone));
        (base, found)
    }

    /// Every case of the sweep for one product and library, of a copy and of a package. The ticket
    /// names the newest version (`stale`: an older one); with the library gone there is no newest.
    #[tokio::test]
    async fn the_table_of_cases_in_libraries_updates_rs_runs_for_a_package_as_well_as_for_a_copy() {
        let (base, packages) = packaged().await;
        assert_eq!(packages.len(), 6, "{packages:?}");
        use CopyState::{Gone, Newest, Older};
        use Stands::{Finished, Held, Refused, SetAside, UnderWay, Waiting};
        // Where the ticket stands, main's copy, whether the running copy differs from it, and the act.
        let table = [
            (Waiting, Older, false, ""),
            (Waiting, Older, true, ""),
            (Waiting, Newest, false, "close"),
            (Waiting, Newest, true, ""),
            (Waiting, Gone, false, "close"),
            (Waiting, Gone, true, ""),
            (Held, Older, false, ""),
            (Held, Older, true, ""),
            (Held, Newest, false, "close"),
            (Held, Newest, true, ""),
            (Held, Gone, false, "close"),
            (Held, Gone, true, ""),
            (UnderWay, Older, false, ""),
            (UnderWay, Older, true, ""),
            (UnderWay, Newest, false, ""),
            (UnderWay, Newest, true, ""),
            (UnderWay, Gone, false, ""),
            (UnderWay, Gone, true, ""),
            (SetAside, Older, false, ""),
            (SetAside, Older, true, ""),
            (SetAside, Newest, false, "close"),
            (SetAside, Newest, true, ""),
            (SetAside, Gone, false, "close"),
            (SetAside, Gone, true, ""),
            (Refused, Older, false, ""),
            (Refused, Older, true, ""),
            (Refused, Newest, false, ""),
            (Refused, Newest, true, ""),
            (Refused, Gone, false, ""),
            (Refused, Gone, true, ""),
            (Finished, Older, false, "file"),
            (Finished, Older, true, "file"),
            (Finished, Newest, false, ""),
            (Finished, Newest, true, ""),
            (Finished, Gone, false, ""),
            (Finished, Gone, true, ""),
        ];
        // The same with a ticket for an older version, where that changes the act.
        let stale = [
            (Waiting, Older, false, "renew"),
            (Waiting, Older, true, "renew"),
            (Held, Older, false, "renew"),
            (Held, Older, true, "renew"),
            (SetAside, Older, false, "afresh"),
            (SetAside, Older, true, "afresh"),
            (UnderWay, Older, true, ""),
            (Refused, Older, false, "file"),
            (Refused, Older, true, "file"),
            (Waiting, Newest, true, ""),
            (SetAside, Newest, true, ""),
            (Waiting, Gone, true, ""),
            (SetAside, Gone, true, ""),
            (SetAside, Gone, false, "close"),
        ];
        let copy = |state, landed| {
            let had = if state == Newest { "new" } else { "had" };
            let newest = if state == Gone { "" } else { "new" };
            Use { product: "shop".into(), library: "petal".into(), state, had: had.into(), newest: newest.into(), also: vec![], runs: if landed { "ran".into() } else { had.into() } }
        };
        let package = |state, landed| {
            let u = &packages.iter().find(|p| p.0 == (state, landed)).unwrap().1;
            Use { product: "shop".into(), library: "petal".into(), state: u.state, had: u.had.clone(), newest: u.newest.clone(), also: vec![], runs: u.runs.clone() }
        };
        type Kind<'a> = (&'a dyn Fn(CopyState, bool) -> Use, &'a str, &'a str);
        let kinds: [Kind; 2] = [(&copy, "new", "old"), (&package, "0.2.0", "0.0.1")];
        for (of, new, old) in kinds {
            for (tree, rows) in [(new, &table[..]), (old, &stale[..])] {
                for &(stands, state, landed, act) in rows {
                    let f = Filed { ticket: 1, product: "shop".into(), library: "petal".into(), tree: tree.into(), stands };
                    let uses = [of(state, landed)];
                    let said: Vec<&str> = plan(&uses, &[f])
                        .iter()
                        .map(|a| match a {
                            Act::File(_) => "file",
                            Act::Renew(..) => "renew",
                            Act::Afresh(..) => "afresh",
                            Act::Close(..) => "close",
                        })
                        .collect();
                    assert_eq!(said.join(" "), act, "{stands:?}, main's copy {state:?}, landed {landed}, the ticket for {tree}");
                }
            }
        }
        // A ticket the person refused for the newest version, and after it an open one for another
        // version: the refusal holds here as it does with no ticket open.
        let beside = [
            (Waiting, Older, false, "close"),
            (Held, Older, false, "close"),
            (SetAside, Older, false, "close"),
            (UnderWay, Older, false, ""),
            (Finished, Older, false, ""),
            // Its copy is on main and does not run yet: it stays, and is not given the version.
            (Waiting, Older, true, ""),
            (Held, Older, true, ""),
            (SetAside, Older, true, ""),
            (UnderWay, Older, true, ""),
            (Waiting, Newest, false, "close"),
            (SetAside, Newest, true, ""),
            (Waiting, Gone, false, "close"),
            (SetAside, Gone, true, ""),
        ];
        for &(stands, state, landed, act) in &beside {
            let had = if state == Newest { "new" } else { "had" };
            let newest = if state == Gone { "" } else { "new" };
            let uses = [Use { product: "shop".into(), library: "petal".into(), state, had: had.into(), newest: newest.into(), also: vec![], runs: if landed { "ran".into() } else { had.into() } }];
            let no = Filed { ticket: 1, product: "shop".into(), library: "petal".into(), tree: "new".into(), stands: Refused };
            let other = Filed { ticket: 2, product: "shop".into(), library: "petal".into(), tree: "old".into(), stands };
            let said: Vec<&str> = plan(&uses, &[no, other])
                .iter()
                .map(|a| match a {
                    Act::File(_) => "file",
                    Act::Renew(..) => "renew",
                    Act::Afresh(..) => "afresh",
                    Act::Close(2, _) => "close",
                    Act::Close(..) => "close another",
                })
                .collect();
            assert_eq!(said.join(" "), act, "refused, and beside it {stands:?}, main's copy {state:?}, landed {landed}");
        }
        // No ticket at all: filed only for an older copy. A product that no longer names the
        // library: its waiting ticket goes, one under way does not.
        let used = |state| Use { product: "shop".into(), library: "petal".into(), state, had: "had".into(), newest: "new".into(), also: vec![], runs: "had".into() };
        assert!(matches!(plan(&[used(Older)], &[])[..], [Act::File(_)]));
        assert!(plan(&[used(Newest)], &[]).is_empty() && plan(&[used(CopyState::Changed)], &[]).is_empty());
        let left = |stands| Filed { ticket: 1, product: "shop".into(), library: "petal".into(), tree: "new".into(), stands };
        assert!(matches!(plan(&[], &[left(SetAside)])[..], [Act::Close(1, Ends::Nothing)]));
        assert!(plan(&[], &[left(UnderWay)]).is_empty() && plan(&[], &[left(Finished)]).is_empty());
        fs::remove_dir_all(base).await.unwrap();
    }

    /// Undoing in the library is a new version like any other, and where two sides of a join hold
    /// different copies, the one released later is taken.
    #[tokio::test]
    async fn two_copies_that_meet_give_way_to_the_newer_one() {
        let (base, mut shelf) = petal("meet", &["shop"]).await;
        let at = repo(&shelf, "shop");
        let mut sides = vec![];
        for text in ["two", "three"] {
            new_petal(&mut shelf, "petal/a.ts", text).await;
            sides.push(shelf.take("petal", &at, "main", text).await.unwrap().unwrap());
        }
        // A third version, so that neither side is the newest.
        new_petal(&mut shelf, "petal/a.ts", "one").await;
        for (ours, theirs) in [(&sides[0], &sides[1]), (&sides[1], &sides[0])] {
            let newer = shelf.newer(&at, ours, theirs).await.unwrap();
            let git::Merged::Commit(joined) = git::merge(&at, ours, theirs, "Join", &newer).await.unwrap() else { panic!("a clash") };
            assert_eq!(copy(&shelf, "shop", &joined).await, "three");
            assert_eq!(refusal(&shelf, "shop", &joined).await, None);
        }
        // Other places that clash are still reported.
        must(&at, &["checkout", "-q", "-B", "a", &sides[0]]).await.unwrap();
        let a = commit(&at, &[("page.ts", "a")]).await;
        must(&at, &["checkout", "-q", "-B", "b", &sides[1]]).await.unwrap();
        let b = commit(&at, &[("page.ts", "b")]).await;
        let newer = shelf.newer(&at, &a, &b).await.unwrap();
        let git::Merged::Conflict(files) = git::merge(&at, &a, &b, "Join", &newer).await.unwrap() else { panic!("no clash") };
        assert_eq!(files, "page.ts");
        fs::remove_dir_all(base).await.unwrap();
    }
}
