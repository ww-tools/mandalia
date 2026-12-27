//! Update tickets: a newer version of a library goes into every product that uses it.
use super::{From, Known, Shelf, folder_in, manifest_at};
use crate::git::{self, must};
use crate::{Engine, brief, run::tail};
use anyhow::{Context, Result};
use domain::libraries::CopyState;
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
    /// The tree of its copy, and of what the library shares now.
    had: String,
    newest: String,
}

/// Where an update ticket stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stands {
    Waiting,
    /// Also while it waits for an answer.
    UnderWay,
    /// mandalia gave up on it.
    SetAside,
    /// The person put it in Backlog.
    Held,
    Closed,
}

/// An update ticket that there is, as far as the next one is concerned.
struct Filed {
    ticket: i64,
    product: String,
    library: String,
    /// Empty once mandalia closed it itself: it then stands for no version.
    tree: String,
    stands: Stands,
}

#[derive(Debug)]
enum Act<'a> {
    File(&'a Use),
    /// A newer version before the work started: the same ticket says so.
    Renew(i64, &'a Use),
    /// Set aside, and now there is a newer version to try.
    Afresh(i64, &'a Use),
    /// Nothing is left for it to do.
    Close(i64),
}

fn stands(t: &Ticket) -> Stands {
    match t.status {
        Status::Todo => Stands::Waiting,
        Status::InProgress | Status::InReview | Status::NeedsYou => Stands::UnderWay,
        Status::Backlog if t.parked && t.simplified => Stands::SetAside,
        Status::Backlog => Stands::Held,
        Status::Done => Stands::Closed,
    }
}

/// What to do so that each older copy has its one update ticket. `filed` is oldest first.
fn plan<'a>(uses: &'a [Use], filed: &[Filed]) -> Vec<Act<'a>> {
    let mut acts = vec![];
    let of = |u: &Use, f: &Filed| f.product == u.product && f.library == u.library;
    // A product that is gone, or no longer names the library.
    acts.extend(filed.iter().filter(|f| !matches!(f.stands, Stands::Closed | Stands::UnderWay) && !uses.iter().any(|u| of(u, f))).map(|f| Act::Close(f.ticket)));
    for u in uses {
        let mine: Vec<&Filed> = filed.iter().filter(|f| of(u, f)).collect();
        let open: Vec<&Filed> = mine.iter().copied().filter(|f| f.stands != Stands::Closed).collect();
        let wanted = u.state == CopyState::Older;
        // A copy that was changed is for the checks to report, not to be written over.
        if u.state == CopyState::Changed {
            continue;
        }
        let kept = open.iter().rev().find(|f| f.stands == Stands::UnderWay).or(open.last()).filter(|f| wanted || f.stands == Stands::UnderWay).map(|f| f.ticket);
        acts.extend(open.iter().filter(|f| Some(f.ticket) != kept && f.stands != Stands::UnderWay).map(|f| Act::Close(f.ticket)));
        match open.iter().find(|f| Some(f.ticket) == kept) {
            Some(f) if f.tree != u.newest => match f.stands {
                Stands::Waiting | Stands::Held => acts.push(Act::Renew(f.ticket, u)),
                Stands::SetAside => acts.push(Act::Afresh(f.ticket, u)),
                // It takes the newest when it starts; what comes after that gets the next ticket.
                Stands::UnderWay | Stands::Closed => {}
            },
            Some(_) => {}
            // Not again for a version that was already dealt with, also by dropping or undoing it.
            None if wanted && mine.iter().rfind(|f| !f.tree.is_empty()).is_none_or(|f| f.tree != u.newest) => acts.push(Act::File(u)),
            None => {}
        }
    }
    acts
}

impl Shelf {
    /// The tree of what a library shares now.
    async fn newest(&self, library: &str) -> Result<Option<String>> {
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
            for library in &m.libraries {
                let one = async {
                    let had = folder_in(&p.repo, main, &format!("vendor/{library}")).await?;
                    let newest = self.newest(library).await?;
                    let state = self.compare(self.find(library).await.as_ref(), had.as_deref()).await?;
                    anyhow::Ok(Use { product: p.slug.clone(), library: library.clone(), state, had: had.unwrap_or_default(), newest: newest.unwrap_or_default() })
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
        let Some(newest) = self.newest(library).await? else { return Ok(None) };
        let folder = match self.find(library).await {
            Some(From::Template(dir)) => return Ok(Some(git::add_tree(repo, &dir).await?)),
            Some(From::Product(p, ..)) => {
                let at = std::env::temp_dir().join(format!("mandalia-take-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
                let _ = fs::remove_dir_all(&at).await;
                let added = async {
                    git::export(&p.repo, &newest, &at).await?;
                    git::add_tree(repo, &at).await
                }
                .await;
                let _ = fs::remove_dir_all(&at).await;
                added?
            }
            None => return Ok(None),
        };
        anyhow::ensure!(folder == newest, "the copy of {library} did not come out as it is kept");
        Ok(Some(folder))
    }

    /// A commit on `main` of the product in `repo` with the newest copy in place. None when main
    /// has it already, or there is no such library.
    async fn take(&self, library: &str, repo: &Path, main: &str, message: &str) -> Result<Option<String>> {
        let Some(newest) = self.bring(library, repo).await? else { return Ok(None) };
        let at = format!("vendor/{library}");
        if folder_in(repo, main, &at).await?.as_deref() == Some(&newest) {
            return Ok(None);
        }
        let tree = git::with_folder(repo, main, &at, &newest).await?;
        Ok(Some(must(repo, &["commit-tree", &tree, "-p", main, "-m", message]).await?))
    }

    /// The titles of those `done` tickets of the library, each with its merged commit, that were
    /// released after the version `had`.
    async fn news(&self, library: &str, had: &str, done: &[(String, String)]) -> Result<Vec<String>> {
        let Some(From::Product(p, released, folder)) = self.find(library).await else { return Ok(vec![]) };
        let Some(since) = version(p, released, &folder, had).await? else { return Ok(vec![]) };
        let mut titles = vec![];
        for (title, merged) in done {
            if git::is_ancestor(&p.repo, merged, released).await? && !git::is_ancestor(&p.repo, merged, &since).await? {
                titles.push(title.clone());
            }
        }
        Ok(titles)
    }

    /// Where both sides of a join changed a copy of a library, the newer released version of it.
    async fn newer(&self, repo: &Path, ours: &str, theirs: &str) -> Result<Vec<(String, String)>> {
        let base = must(repo, &["merge-base", ours, theirs]).await?;
        let mut names = manifest_at(repo, ours).await.map(|m| m.libraries).unwrap_or_default();
        names.extend(manifest_at(repo, theirs).await.map(|m| m.libraries).unwrap_or_default());
        names.sort();
        names.dedup();
        let mut taken = vec![];
        for library in names {
            let at = format!("vendor/{library}");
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
async fn version(p: &Known, released: &str, folder: &str, had: &str) -> Result<Option<String>> {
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
fn words(library: &str, product: &str, from_product: bool, titles: &[String]) -> String {
    let news = if !titles.is_empty() {
        format!("What is new in {library}:\n{}", titles.iter().map(|t| format!("- {t}")).collect::<Vec<_>>().join("\n"))
    } else if from_product {
        format!("{library} was changed, and there is no list of what is new.")
    } else {
        format!("A newer {library} came with mandalia.")
    };
    format!(
        "{library} has a newer version. This puts it into {product}.\n\n{news}\n\nYou do not need to do anything. If {product} does not work with it as it is, {product} is fitted to it, and until then it stays as it was."
    )
}

impl Engine {
    pub(crate) async fn library_name(&self, library: &str) -> Result<String> {
        Ok(self.shelf().await?.product(library).map_or_else(|| library.to_owned(), |p| p.name.clone()))
    }

    /// The titles of what a product gets with the newest version of a library.
    async fn library_news(&self, shelf: &Shelf, library: &str, had: &str) -> Result<Vec<String>> {
        let Some(p) = shelf.product(library) else { return Ok(vec![]) };
        let done = self.store.tickets(&Filter { product: Some(p.key.clone()), status: Some("done".into()), ..Filter::default() }).await?;
        let done: Vec<(String, String)> = done.into_iter().filter(|t| t.resolution == Some(Resolution::Done)).filter_map(|t| Some((t.title, t.merged_commit?))).collect();
        shelf.news(library, had, &done).await
    }

    /// Files and keeps up the update tickets of every product on this computer.
    pub(crate) async fn update_libraries(&self) -> Result<()> {
        let _one = self.updating.lock().await;
        let shelf = self.shelf().await?;
        let tickets = self.store.updates().await?;
        let products = self.store.products().await?;
        let filed: Vec<Filed> = tickets
            .iter()
            .filter_map(|t| {
                let product = products.iter().find(|c| c.product.id == t.product_id)?.product.slug.clone();
                Some(Filed { ticket: t.id, product, library: t.takes.clone()?, tree: t.takes_tree.clone().unwrap_or_default(), stands: stands(t) })
            })
            .collect();
        let uses = shelf.uses().await;
        for act in plan(&uses, &filed) {
            // One that goes wrong holds up no other.
            if let Err(why) = self.keep_up(&shelf, &products, &act).await {
                eprintln!("an update of a library, {act:?}: {why:#}");
            }
        }
        Ok(())
    }

    async fn keep_up(&self, shelf: &Shelf, products: &[ProductCard], act: &Act<'_>) -> Result<()> {
        let (ticket, u) = match *act {
            Act::Close(id) => {
                let t = self.store.ticket(id).await?;
                self.close_update(&t).await?;
                return Ok(());
            }
            Act::File(u) => (None, u),
            Act::Renew(id, u) | Act::Afresh(id, u) => (Some(id), u),
        };
        let Some(product) = products.iter().map(|c| &c.product).find(|p| p.slug == u.product) else { return Ok(()) };
        let library = shelf.product(&u.library);
        let name = library.map_or(u.library.as_str(), |l| &l.name);
        let titles = self.library_news(shelf, &u.library, &u.had).await?;
        let body = words(name, &product.name, library.is_some(), &titles);
        let title = format!("Take in the newest {name}");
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

    async fn close_update(&self, t: &Ticket) -> Result<()> {
        self.store.comment(t.id, "mandalia", "Nothing is left to do here: the product has the newest version already, or no longer uses the library.").await?;
        // The version it was for may come back, and is then filed again.
        self.store.forget_update(t.id).await?;
        self.store.set_status(t.id, Status::Done, Some(Resolution::Dropped), "mandalia").await?;
        self.tell("tickets", Some(t.product_id), Some(t.id));
        Ok(())
    }

    /// The branch of an update ticket: main with the newest copy. None when there is nothing to
    /// take, and the ticket is then closed.
    pub(crate) async fn take_library(&self, t: &Ticket, p: &Product, library: &str) -> Result<Option<String>> {
        let _turn = self.turn(p.id).await;
        self.take_in(p).await?;
        let repo = self.repo(&p.slug);
        let main = must(&repo, &["rev-parse", "main"]).await?;
        let shelf = self.shelf().await?;
        let uses = manifest_at(&repo, &main).await.is_some_and(|m| m.libraries.iter().any(|l| l == library));
        let at = format!("vendor/{library}");
        let had = folder_in(&repo, &main, &at).await?;
        let head = if uses { shelf.take(library, &repo, &main, &format!("{}: {}", t.key, t.title)).await? } else { None };
        let (Some(head), Some(had)) = (head, had) else {
            self.close_update(t).await?;
            return Ok(None);
        };
        must(&repo, &["update-ref", &format!("refs/heads/t/{}", t.key), &head]).await?;
        // A working copy of an earlier try holds the old branch.
        let _ = fs::remove_dir_all(self.config.data.join("work").join(&p.slug).join(&t.key)).await;
        self.store.branch(t.id, &head).await?;
        let name = shelf.product(library).map_or(library, |l| &l.name);
        let newest = folder_in(&repo, &head, &at).await?.context("the copy is not there")?;
        let titles = self.library_news(&shelf, library, &had).await?;
        let body = words(name, &p.name, shelf.product(library).is_some(), &titles);
        if t.takes_tree.as_ref() != Some(&newest) {
            self.store.renew_update(t.id, &Update { library, tree: &newest, title: &t.title, body: &body, works: "" }).await?;
        }
        // Said before it has landed, and also shown when it never does.
        let summary = if titles.is_empty() { format!("{} takes in the newest {name}.", p.name) } else { format!("Newest {name}: {}.", titles.join("; ")) };
        let summary: String = summary.chars().take(500).collect();
        self.store.plain_summary(t.id, &summary).await?;
        Ok(Some(head))
    }

    /// Why an update ticket may not stand: it went back to an older copy to pass the checks.
    pub(crate) async fn old_copy_back(&self, t: &Ticket, p: &Product, head: &str) -> Result<Option<String>> {
        let (Some(library), Some(tree)) = (&t.takes, &self.store.ticket(t.id).await?.takes_tree) else { return Ok(None) };
        let copy = folder_in(&self.repo(&p.slug), head, &format!("vendor/{library}")).await?;
        if copy.as_ref() == Some(tree) || copy == self.shelf().await?.newest(library).await? {
            return Ok(None);
        }
        Ok(Some(format!("vendor/{library} is not the newer copy this ticket takes in. Put /in/libraries/{library} there and change how the product uses it instead.")))
    }

    /// For the builder of an update ticket whose checks failed: what changed in the library.
    pub(crate) async fn library_change(&self, a: &Attempt, p: &Product, library: &str, work: &Path) -> Result<String> {
        let repo = self.repo(&p.slug);
        let at = format!("vendor/{library}");
        let had = folder_in(&repo, "main", &at).await?;
        let new = folder_in(work, "HEAD", &at).await?;
        if let (Some(had), Some(new)) = (had, new) {
            let diff = must(work, &["diff", &had, &new]).await?;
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
                Act::Close(t) => format!("close {t}"),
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
        let said = words("Petal", "Shop", true, &titles);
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
        let landed = filed(&shelf, 2, "blog", Stands::Closed).await;
        assert!(sweep(&shelf, &[set_aside, landed]).await.is_empty());
        assert_eq!(copy(&shelf, "shop", "main").await, "one");
        assert_eq!(refusal(&shelf, "shop", "main").await, None);

        // A newer version starts it afresh.
        let filed = [filed(&shelf, 1, "shop", Stands::SetAside).await, filed(&shelf, 2, "blog", Stands::Closed).await];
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
        let closed = filed(&shelf, 1, "shop", Stands::Closed).await;
        assert!(sweep(&shelf, std::slice::from_ref(&closed)).await.is_empty());
        // One that waits while the product got the version some other way has nothing left to do.
        let left = filed(&shelf, 3, "shop", Stands::Waiting).await;
        assert_eq!(sweep(&shelf, &[left]).await, ["close 3"]);
        new_petal(&mut shelf, "petal/a.ts", "five").await;
        assert_eq!(sweep(&shelf, &[closed]).await, ["file shop"]);
        // Dropped by the person: not filed again for the same version.
        let dropped = filed(&shelf, 4, "shop", Stands::Closed).await;
        assert!(sweep(&shelf, &[dropped]).await.is_empty());

        // Undone before the update started, then brought back: the ticket mandalia closed itself
        // does not count, and the one the person dropped before it still does.
        new_petal(&mut shelf, "petal/a.ts", "six").await;
        let dropped = filed(&shelf, 5, "shop", Stands::Closed).await;
        new_petal(&mut shelf, "petal/a.ts", "seven").await;
        let waiting = filed(&shelf, 6, "shop", Stands::Waiting).await;
        new_petal(&mut shelf, "petal/a.ts", "four").await;
        assert_eq!(sweep(&shelf, std::slice::from_ref(&waiting)).await, ["close 6"]);
        let withdrawn = [dropped, Filed { tree: String::new(), stands: Stands::Closed, ..waiting }];
        new_petal(&mut shelf, "petal/a.ts", "seven").await;
        assert_eq!(sweep(&shelf, &withdrawn).await, ["file shop"]);
        new_petal(&mut shelf, "petal/a.ts", "six").await;
        assert!(sweep(&shelf, &withdrawn).await.is_empty());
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
