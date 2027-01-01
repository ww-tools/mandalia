//! Libraries: what is shared, who uses what, and what is still told of a product's old copy.
//! A library is had as a package, by its number. A copy in `vendor/` is from before: it is read so
//! that it can move to the package, and never written.
use crate::git::{self, must};
use crate::github::packages::Newest;
use crate::{Engine, manifest};
use anyhow::Result;
use domain::libraries::{Libraries, LibraryUser, UsedLibrary, is_folder};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use store::Attempt;
use tokio::fs;

mod leftovers;
mod packaged;
mod updates;
pub(crate) use updates::set_aside;

/// A product on this computer, as far as libraries are concerned.
struct Known {
    /// `Product::home`: what tickets and records call it, which renaming leaves.
    slug: String,
    /// Every short name it has or had.
    names: Vec<String>,
    key: String,
    name: String,
    repo: PathBuf,
    main: Option<String>,
    released: Option<String>,
    given: Option<packaged::Given>,
}

/// The libraries this computer has, and what GitHub named of the others.
struct Shelf {
    products: Vec<Known>,
    /// By repository.
    outside: BTreeMap<String, Newest>,
}

async fn manifest_at(repo: &Path, commit: &str) -> Option<manifest::Manifest> {
    manifest::read(&must(repo, &["show", &format!("{commit}:mandalia.json")]).await.ok()?).ok()
}

/// The tree of a folder in a commit; nothing when it is not a folder there.
async fn folder_in(repo: &Path, commit: &str, folder: &str) -> Result<Option<String>> {
    let at = format!("{commit}:{folder}");
    Ok(match git::rev(repo, &at).await? {
        Some(id) if must(repo, &["cat-file", "-t", &id]).await? == "tree" => Some(id),
        _ => None,
    })
}

/// The libraries `commit` names as copies, each with the tree in its folder.
async fn named_copies(repo: &Path, commit: &str) -> Result<BTreeMap<String, Option<String>>> {
    let mut found = BTreeMap::new();
    for name in manifest_at(repo, commit).await.map(|m| m.libraries).unwrap_or_default() {
        let tree = folder_in(repo, commit, &format!("vendor/{name}")).await?;
        found.insert(name, tree);
    }
    Ok(found)
}

/// The folder the product shared in one of its versions. Only this is read, so that an old
/// `mandalia.json` counts even if it would not be accepted whole today.
async fn shared_at(repo: &Path, commit: &str) -> Option<String> {
    let text = must(repo, &["show", &format!("{commit}:mandalia.json")]).await.ok()?;
    let shares = serde_json::from_str::<serde_json::Value>(&text).ok()?.get("shares")?.as_str()?.to_owned();
    is_folder(&shares).then_some(shares)
}

/// Where a library's repository keeps each tree it released, by the tree's own id. It is written
/// down at the release and never worked out from the history: the person's own merges decide how
/// that looks. It is saved and removed with the repository.
fn kept_at(tree: &str) -> String {
    format!("refs/shared/{tree}")
}

/// Writes down what `commit` shares, if anything, as a released version.
pub(crate) async fn keep_released(repo: &Path, commit: &str) -> Result<()> {
    if let Some(folder) = shared_at(repo, commit).await
        && let Some(tree) = folder_in(repo, commit, &folder).await?
    {
        must(repo, &["update-ref", &kept_at(&tree), &tree]).await?;
    }
    Ok(())
}

/// For a project that is taken in with a history: which of its versions were released elsewhere is
/// not known, so everything it shared up to `commit` counts, on whichever side of a merge.
pub(crate) async fn keep_history(repo: &Path, commit: &str) -> Result<()> {
    let log = async |paths: &[&str]| must(repo, &[&["log", "--full-history", "--format=%H", commit, "--"], paths].concat()).await;
    let mut folders = BTreeSet::new();
    for c in log(&["mandalia.json"]).await?.lines() {
        folders.extend(shared_at(repo, c).await);
    }
    if folders.is_empty() {
        return Ok(());
    }
    let paths: Vec<&str> = folders.iter().map(String::as_str).chain(["mandalia.json"]).collect();
    for c in log(&paths).await?.lines() {
        keep_released(repo, c).await?;
    }
    Ok(())
}

impl Shelf {
    /// The one name of a library that may be called by an older or a newer one.
    fn known_as<'a>(&'a self, name: &'a str) -> &'a str {
        self.product(name).map_or(name, |p| &p.slug)
    }

    /// The copies `commit` names under "libraries": each library's name and folder.
    async fn copies(&self, repo: &Path, commit: &str) -> BTreeSet<(String, String)> {
        let named = manifest_at(repo, commit).await.map(|m| m.libraries).unwrap_or_default();
        named.into_iter().map(|n| (self.known_as(&n).to_owned(), format!("vendor/{n}"))).collect()
    }

    /// The libraries `commit` names as copies.
    async fn used(&self, repo: &Path, commit: &str) -> BTreeSet<String> {
        self.copies(repo, commit).await.into_iter().map(|(name, _)| name).collect()
    }

    /// Where `commit` keeps its copy of `library`; where one would be when it has none.
    async fn copy_at(&self, repo: &Path, commit: &str, library: &str) -> String {
        let found = self.copies(repo, commit).await.into_iter().find(|(n, _)| n == self.known_as(library));
        found.map_or_else(|| format!("vendor/{library}"), |(_, at)| at)
    }

    /// The tree of that copy.
    async fn copy_in(&self, repo: &Path, commit: &str, library: &str) -> Result<Option<String>> {
        folder_in(repo, commit, &self.copy_at(repo, commit, library).await).await
    }

    fn product(&self, slug: &str) -> Option<&Known> {
        self.products.iter().find(|p| p.slug == slug || p.names.iter().any(|n| n == slug))
    }

    /// The product that is the library `slug`, its released commit and the folder it shares there.
    async fn find(&self, slug: &str) -> Option<(&Known, &str, String)> {
        let p = self.product(slug)?;
        let released = p.released.as_deref()?;
        let folder = manifest_at(&p.repo, released).await?.shares?;
        Some((p, released, folder))
    }

    /// The libraries among `named` that `slug` can note work for: each is a product here that
    /// shares something. One that only came with mandalia has no backlog.
    async fn with_backlog(&self, slug: &str, named: Vec<String>) -> Vec<String> {
        let mut found = BTreeSet::new();
        for library in named {
            if self.known_as(&library) != slug && self.find(&library).await.is_some() {
                // A builder may call it by any name it has had.
                found.extend(self.product(&library).into_iter().flat_map(|p| p.names.clone()));
            }
        }
        found.into_iter().collect()
    }

    /// Whether `from` uses `to`, itself or through other libraries.
    async fn reaches(&self, from: &str, to: &str) -> bool {
        let (to, mut next, mut seen) = (self.known_as(to), vec![from.to_owned()], BTreeSet::new());
        while let Some(name) = next.pop() {
            if self.known_as(&name) == to {
                return true;
            }
            let Some(p) = self.product(&name).filter(|p| seen.insert(p.slug.clone())) else { continue };
            if let Some(main) = &p.main
                && let Some(m) = manifest_at(&p.repo, main).await
            {
                next.extend(m.libraries);
            }
        }
        false
    }

    /// Why `commit` of a product may not stand as it is, in words for the person. None when it may.
    /// `undoes` is the merge that the ticket takes back, if it is an undo.
    async fn refusal(&self, repo: &Path, commit: &str, m: &manifest::Manifest, undoes: Option<&str>) -> Result<Option<String>> {
        if let Some(folder) = &m.shares
            && folder_in(repo, commit, folder).await?.is_none()
        {
            return Ok(Some(format!("mandalia.json shares the folder {folder}, which is not in the product.")));
        }
        // A copy that was there before this change stays as it was. Nothing else is one, but for what
        // an undo brings back: the copy from before the undone change, when that change took it out
        // or replaced it and main is still as the change left it ("not there" is a state too).
        // Without the second half, undoing an old update would put a copy back beside the package.
        let base = git::git(repo, &["merge-base", "main", commit]).await?.stdout.trim().to_owned();
        let mut had = named_copies(repo, &base).await?;
        if let Some(merge) = undoes {
            let left = named_copies(repo, merge).await?;
            let before = named_copies(repo, &format!("{merge}^1")).await?;
            let back: Vec<_> = before.into_iter().filter(|(name, was)| left.get(name) != Some(was) && left.get(name) == had.get(name)).collect();
            had.extend(back);
        }
        for name in &m.libraries {
            let at = format!("vendor/{name}");
            let called = self.product(name).map_or(name.as_str(), |p| &p.name);
            let Some(was) = had.get(name) else {
                return Ok(Some(format!(
                    "{called} cannot be copied into a product: a library is used as a package. Take {name} out of \"libraries\" in mandalia.json, and {at} with it. Where a package is listed for it, add that to package.json."
                )));
            };
            if was.is_none() || folder_in(repo, commit, &at).await? != *was {
                return Ok(Some(format!("{at} is an old copy of {called}, which is not changed any more. Put it back as it was, or move to the package.")));
            }
        }
        Ok(None)
    }

    /// What the page of the product `slug` says.
    async fn page(&self, slug: &str) -> Result<Libraries> {
        let Some(this) = self.product(slug) else { return Ok(Libraries::default()) };
        let shared = self.find(slug).await;
        let mut page = Libraries { shares: shared.is_some(), ..Libraries::default() };
        for p in &self.products {
            let Some(main) = &p.main else { continue };
            let mut named = self.used(&p.repo, main).await;
            named.extend(self.packages_in(&p.repo, main).await);
            for name in &named {
                if p.slug != this.slug && name != slug {
                    continue;
                }
                let Some(packaged::Shown { copy, version, numbered }) = self.shown(p, name).await else { continue };
                if p.slug == this.slug {
                    let library = self.product(name);
                    page.uses.push(UsedLibrary { slug: name.clone(), name: library.map_or_else(|| name.clone(), |l| l.name.clone()), key: library.map(|l| l.key.clone()), copy, version, numbered });
                } else {
                    page.used_by.push(LibraryUser { key: p.key.clone(), name: p.name.clone(), copy, version, numbered });
                }
            }
        }
        Ok(page)
    }

    /// Each product once, by its one name: any of them may be a library.
    fn each(&self) -> BTreeSet<String> {
        self.products.iter().map(|p| p.slug.clone()).collect()
    }

    /// Puts the released shared folder of each library, but not of `but`, into `to`: for reading.
    async fn lay_out(&self, to: &Path, but: &str) -> Result<()> {
        for p in &self.products {
            for name in p.names.iter().filter(|n| self.known_as(n) != self.known_as(but)) {
                let Some((p, released, folder)) = self.find(name).await else { continue };
                let dest = to.join(name);
                // One library that cannot be read does not stop the work on every product.
                let put = async {
                    match folder_in(&p.repo, released, &folder).await? {
                        Some(tree) => git::export(&p.repo, &tree, &dest).await,
                        None => Ok(()),
                    }
                };
                if let Err(why) = put.await {
                    eprintln!("the library {name}: {why:#}");
                    let _ = fs::remove_dir_all(&dest).await;
                }
            }
        }
        Ok(())
    }
}

impl Engine {
    async fn shelf(&self) -> Result<Shelf> {
        let (mut products, published, repos) = (vec![], self.store.published().await?, self.store.package_repos().await?);
        for p in self.store.products().await?.into_iter().map(|c| c.product) {
            let all = self.store.numbered(p.id).await?;
            let at = p.github_url.as_deref().and_then(|u| u.strip_prefix("https://github.com/")).or_else(|| all.iter().find_map(|r| r.package_repo.as_deref())).map(str::to_owned);
            let coming = all.iter().take_while(|r| r.package_sent_at.is_none()).filter_map(|r| r.package_tree.clone()).collect();
            let on = published.iter().any(|(slug, _)| *slug == p.slug);
            let theirs = repos.iter().filter(|r| r.0 == p.id).map(|r| r.1.clone()).collect();
            let given = at.map(|repo| packaged::Given { repo, repos: theirs, out: all.into_iter().filter(|r| r.package_sent_at.is_some()).collect(), on, coming });
            let (slug, names) = (p.home().to_owned(), p.slugs().map(str::to_owned).collect());
            products.push(Known { repo: self.repo(&slug), slug, names, key: p.key, name: p.name, main: p.main_commit, released: p.released_commit, given });
        }
        Ok(Shelf { products, outside: self.newest_outside().await? })
    }

    /// The libraries with a backlog here that a ticket's work uses, on main or in `work`.
    pub(crate) async fn library_backlogs(&self, p: &store::Product, work: &Path) -> Result<Vec<String>> {
        let (shelf, repo) = (self.shelf().await?, self.repo(p.home()));
        let mut named: Vec<String> = shelf.used(&repo, "main").await.into_iter().collect();
        named.extend(manifest::load(work).await.map(|m| m.libraries).unwrap_or_default());
        named.extend(shelf.packages_in(&repo, "main").await);
        Ok(shelf.with_backlog(p.home(), named).await)
    }

    /// See `Shelf::refusal`. `ticket` is the one whose work `commit` is, if any.
    pub(crate) async fn library_refusal(&self, slug: &str, commit: &str, m: &manifest::Manifest, ticket: Option<i64>) -> Result<Option<String>> {
        let mut undoes = None;
        if let Some(id) = ticket
            && let Some(undone) = self.store.ticket(id).await?.reverts
        {
            undoes = self.store.ticket(undone).await?.merged_commit;
        }
        self.shelf().await?.refusal(&self.repo(slug), commit, m, undoes.as_deref()).await
    }

    pub async fn libraries_of(&self, slug: &str) -> Result<Libraries> {
        let shelf = self.shelf().await?;
        // Asked by the name it has now; records and tickets go by its first one.
        let slug = shelf.known_as(slug);
        let mut page = shelf.page(slug).await?;
        self.add_leftovers(&shelf, slug, &mut page).await?;
        self.add_packages(slug, &mut page).await?;
        self.say_why(&shelf, slug, &mut page).await?;
        Ok(page)
    }

    /// What a builder is told of libraries, with the address of each that `own` is to use as a package.
    pub(crate) async fn library_brief(&self, own: &str) -> Result<String> {
        let shelf = self.shelf().await?;
        let mut said = crate::brief::LIBRARIES.to_owned();
        for p in shelf.products.iter().filter(|p| p.slug != own) {
            if let Some((_, address)) = shelf.address_for(&self.repo(own), "main", &p.slug).await {
                said.push_str(&format!("- {} is a package: {address}\n", p.slug));
            }
        }
        Ok(said)
    }

    /// The libraries of a Claude step, in its /in/libraries, which it can only read.
    pub(crate) async fn put_libraries(&self, a: &Attempt) -> Result<()> {
        let own = self.store.product_by_id(a.product_id).await?.slug;
        self.shelf().await?.lay_out(&self.run_dir(a.id).join("in/libraries"), &own).await
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::products::{FROM_FOLDER, TakenIn, bring_in, bring_up_to_date};
    use domain::libraries::CopyState;
    use domain::results::{self, BuildAnswer};

    /// A folder for one test.
    pub(super) async fn shelf(test: &str) -> (PathBuf, Shelf) {
        git::prepare().await.unwrap();
        let base = std::env::temp_dir().join(format!("mandalia-library-{test}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base).await;
        fs::create_dir_all(&base).await.unwrap();
        let shelf = Shelf { products: vec![], outside: BTreeMap::new() };
        (base, shelf)
    }

    pub(super) async fn write(file: &Path, text: &str) {
        fs::create_dir_all(file.parent().unwrap()).await.unwrap();
        fs::write(file, text).await.unwrap();
    }

    pub(super) async fn commit(repo: &Path, files: &[(&str, &str)]) -> String {
        for (file, text) in files {
            write(&repo.join(file), text).await;
        }
        must(repo, &["add", "-A"]).await.unwrap();
        must(repo, &["commit", "-q", "--allow-empty", "-m", "work"]).await.unwrap();
        must(repo, &["rev-parse", "HEAD"]).await.unwrap()
    }

    pub(super) fn file(more: &str) -> String {
        format!(r#"{{"schema":1,{more}"checks":[{{"name":"t","run":"t"}}],"run":{{"command":"c","health":"/h","pages":"dist"}}}}"#)
    }

    /// A released product with this in its mandalia.json and these files.
    pub(super) async fn add(base: &Path, shelf: &mut Shelf, slug: &str, more: &str, files: &[(&str, &str)]) {
        let repo = base.join(slug);
        fs::create_dir_all(&repo).await.unwrap();
        must(&repo, &["init", "-q", "-b", "main"]).await.unwrap();
        let manifest = file(more);
        let head = commit(&repo, &[files, &[("mandalia.json", manifest.as_str())]].concat()).await;
        keep_released(&repo, &head).await.unwrap();
        let key = slug.to_uppercase();
        let name = format!("{}{}", &key[..1], &slug[1..]);
        shelf.products.push(Known { names: vec![slug.into()], slug: slug.into(), key, name, repo, main: Some(head.clone()), released: Some(head), given: None });
    }

    /// Releases `commit` of a product, as a release does.
    pub(super) async fn release(shelf: &mut Shelf, slug: &str, commit: &str) {
        let p = shelf.products.iter_mut().find(|p| p.slug == slug).unwrap();
        keep_released(&p.repo, commit).await.unwrap();
        (p.released, p.main) = (Some(commit.into()), Some(commit.into()));
    }

    /// What the check says about a ticket that leaves `slug` with these files.
    pub(super) async fn said(shelf: &Shelf, slug: &str, more: &str, files: &[(&str, &str)]) -> Option<String> {
        let repo = &shelf.product(slug).unwrap().repo;
        must(repo, &["checkout", "-q", "-B", "t/1", "main"]).await.unwrap();
        let manifest = file(more);
        let head = commit(repo, &[files, &[("mandalia.json", manifest.as_str())]].concat()).await;
        must(repo, &["checkout", "-q", "main"]).await.unwrap();
        shelf.refusal(repo, &head, &manifest::read(&manifest).unwrap(), None).await.unwrap()
    }

    pub(super) const USES_PETAL: &str = r#""libraries":["petal"],"#;

    #[tokio::test]
    async fn a_renamed_library_is_used_by_its_old_name_and_by_its_new_one() {
        let (base, mut shelf) = shelf("renamed").await;
        add(&base, &mut shelf, "petal", r#""shares":"petal","#, &[("petal/a.ts", "a")]).await;
        add(&base, &mut shelf, "shop", "", &[]).await;
        shelf.products[0].names = vec!["bloom".into(), "petal".into()];
        for (named, at) in [("petal", "vendor/petal"), ("bloom", "vendor/bloom")] {
            let repo = shelf.product("shop").unwrap().repo.clone();
            let head = commit(&repo, &[("mandalia.json", &file(&format!(r#""libraries":["{named}"],"#)))]).await;
            assert_eq!(shelf.used(&repo, &head).await, BTreeSet::from(["petal".to_owned()]), "{named}");
            assert_eq!(shelf.copy_at(&repo, &head, "petal").await, at, "{named}");
        }
        let to = base.join("in");
        shelf.lay_out(&to, "shop").await.unwrap();
        assert!(to.join("petal/a.ts").is_file() && to.join("bloom/a.ts").is_file());
        // Under neither name is it a library of its own.
        let own = base.join("own");
        shelf.lay_out(&own, "bloom").await.unwrap();
        assert!(!own.join("petal").exists() && !own.join("bloom").exists());
        let _ = fs::remove_dir_all(base).await;
    }

    #[tokio::test]
    async fn work_noticed_for_a_library_is_filed_there() {
        let (base, mut shelf) = shelf("noticed").await;
        add(&base, &mut shelf, "petal", r#""shares":"petal","#, &[("petal/a.ts", "a")]).await;
        add(&base, &mut shelf, "plain", "", &[]).await;
        let named = ["petal", "plain", "shop", "petal", "nothing"].map(str::to_owned).to_vec();
        let libraries = shelf.with_backlog("shop", named).await;
        assert_eq!(libraries, ["petal"]);
        let answer = |more: &str| format!(r#"{{"outcome":"done","summary":"s","plain_summary":"p","discovered":[{{"title":"t","body":"b"{more}}}]}}"#);
        let noticed = |more: &str| results::read::<BuildAnswer>(&answer(more), 0, &libraries, &Default::default()).map(|a| a.discovered[0].product.clone());
        assert_eq!(noticed(r#","product":"petal""#), Ok(Some("petal".into())));
        assert_eq!(noticed(""), Ok(None));
        for other in ["plain", "shop", ""] {
            let why = noticed(&format!(r#","product":"{other}""#)).unwrap_err();
            assert!(why[0].contains("not a library"), "{why:?}");
        }
        assert!(results::filing_rule(&libraries).contains(": petal,"));
        let _ = fs::remove_dir_all(base).await;
    }

    #[tokio::test]
    async fn an_old_copy_stays_as_it_was_and_can_only_be_removed() {
        let (base, mut shelf) = shelf("copies").await;
        add(&base, &mut shelf, "petal", r#""shares":"petal","#, &[("petal/a.ts", "one")]).await;
        add(&base, &mut shelf, "shop", USES_PETAL, &[("vendor/petal/a.ts", "one")]).await;
        assert_eq!(said(&shelf, "shop", USES_PETAL, &[("page.ts", "work")]).await, None);
        for files in [[("vendor/petal/a.ts", "by hand")], [("vendor/petal/mine.ts", "x")]] {
            let why = said(&shelf, "shop", USES_PETAL, &files).await;
            assert!(why.as_deref().is_some_and(|w| w.contains("is an old copy of Petal")), "{why:?}");
        }
        assert_eq!(said(&shelf, "shop", "", &[]).await, None);
        let no = said(&shelf, "shop", r#""shares":"kit","#, &[]).await;
        assert!(no.as_deref().is_some_and(|w| w.contains("shares the folder kit")), "{no:?}");
        for bad in [r#""libraries":["../x"],"#, r#""shares":"../x","#, r#""shares":"","#] {
            assert!(manifest::read(&file(bad)).is_err(), "{bad}");
        }

        // What a step reads is exactly the released folder.
        let to = base.join("in");
        shelf.lay_out(&to, "shop").await.unwrap();
        assert_eq!(fs::read_to_string(to.join("petal/a.ts")).await.unwrap(), "one");
        assert!(!to.join("shop").exists());

        // The page says who holds a copy, also once the library is gone.
        let page = shelf.page("petal").await.unwrap();
        assert!(page.shares && page.uses.is_empty());
        assert_eq!(page.used_by.iter().map(|u| (u.name.as_str(), u.copy)).collect::<Vec<_>>(), [("Shop", CopyState::Copy)]);
        shelf.products.retain(|p| p.slug != "petal");
        assert_eq!(shelf.page("shop").await.unwrap().uses[0].copy, CopyState::Gone);
        fs::remove_dir_all(base).await.unwrap();
    }

    /// The person's way back when a move turns out badly: the product gets what it had itself.
    #[tokio::test]
    async fn undoing_the_move_to_the_package_brings_back_the_copy_the_product_had_and_no_other() {
        let (base, mut shelf) = shelf("undo").await;
        add(&base, &mut shelf, "petal", r#""shares":"petal","#, &[("petal/a.ts", "one")]).await;
        add(&base, &mut shelf, "shop", USES_PETAL, &[("vendor/petal/a.ts", "one")]).await;
        let repo = shelf.product("shop").unwrap().repo.clone();
        let merge = async |work: &str| {
            must(&repo, &["checkout", "-q", "main"]).await.unwrap();
            must(&repo, &["merge", "-q", "--no-ff", "-m", "merged", work]).await.unwrap();
            must(&repo, &["rev-parse", "main"]).await.unwrap()
        };
        // Work from before the move, which had the copy and did not take it out.
        must(&repo, &["checkout", "-q", "-b", "t/other"]).await.unwrap();
        commit(&repo, &[("page.ts", "work")]).await;
        let other = merge("t/other").await;
        must(&repo, &["checkout", "-q", "-b", "t/move"]).await.unwrap();
        fs::remove_dir_all(repo.join("vendor")).await.unwrap();
        commit(&repo, &[("mandalia.json", &file("")), ("package.json", "{}")]).await;
        let moved = merge("t/move").await;
        // As a build step takes a change back.
        must(&repo, &["checkout", "-q", "-b", "t/undo"]).await.unwrap();
        must(&repo, &["revert", "--no-edit", "-m", "1", &moved]).await.unwrap();
        let back = must(&repo, &["rev-parse", "HEAD"]).await.unwrap();
        let named = manifest::read(&file(USES_PETAL)).unwrap();
        let says = async |commit: &str, undoes: Option<&str>| shelf.refusal(&repo, commit, &named, undoes).await.unwrap().unwrap_or_default();
        assert_eq!(says(&back, Some(&moved)).await, "");
        for undoes in [None, Some(other.as_str())] {
            assert!(says(&back, undoes).await.contains("cannot be copied into a product"), "{undoes:?}");
        }
        let changed = commit(&repo, &[("vendor/petal/a.ts", "by hand")]).await;
        assert!(says(&changed, Some(&moved)).await.contains("is an old copy of Petal"));
        // Once the undo is in, the copy is one from before, for any other work.
        must(&repo, &["reset", "-q", "--hard", &back]).await.unwrap();
        merge("t/undo").await;
        assert_eq!(said(&shelf, "shop", USES_PETAL, &[("page.ts", "more")]).await, None);
        fs::remove_dir_all(base).await.unwrap();
    }

    /// What an undo is, not one example of it. The product starts with the copy "one". Each row:
    /// the merged tickets (an update to that copy, "move", "page", or "undo" of the one before),
    /// which of them is undone, what the undo leaves, and whether that may stand.
    #[tokio::test]
    async fn an_undo_brings_back_only_the_copy_that_the_undone_change_took_out_or_replaced() {
        const PACKAGE: &str = "package only";
        let rows: [(&[&str], usize, &str, bool); 17] = [
            (&["move"], 0, "one", true),
            (&["two"], 0, "one", true),
            (&["two", "page"], 0, "one", true),
            (&["page"], 0, "one", true),
            (&["two", "page"], 1, "one", false),
            (&["two", "move"], 0, PACKAGE, true),
            (&["two", "move"], 0, "one", false),
            (&["two", "move"], 1, "two", true),
            (&["two", "move"], 1, "one", false),
            (&["two", "three"], 0, "three", true),
            (&["two", "three"], 0, "one", false),
            (&["two", "three"], 1, "two", true),
            (&["two"], 0, "by hand", false),
            (&["move"], 0, "by hand", false),
            (&["move", "page"], 1, "one", false),
            (&["two", "undo"], 1, "two", true),
            (&["move", "undo"], 1, PACKAGE, true),
        ];
        let (base, mut shelf) = shelf("undone").await;
        add(&base, &mut shelf, "petal", r#""shares":"petal","#, &[("petal/a.ts", "one")]).await;
        for (row, (tickets, undone, leaves, stands)) in rows.into_iter().enumerate() {
            let slug = format!("shop{row}");
            add(&base, &mut shelf, &slug, USES_PETAL, &[("vendor/petal/a.ts", "one")]).await;
            let repo = shelf.product(&slug).unwrap().repo.clone();
            // The branch ends with this of the library: a copy with these words, or the package alone.
            let put = async |copy: &str| {
                let _ = fs::remove_dir_all(repo.join("vendor")).await;
                match copy {
                    PACKAGE => commit(&repo, &[("mandalia.json", file("").as_str())]).await,
                    _ => commit(&repo, &[("vendor/petal/a.ts", copy), ("mandalia.json", file(USES_PETAL).as_str())]).await,
                }
            };
            let mut merges: Vec<String> = vec![];
            for ticket in tickets {
                must(&repo, &["checkout", "-q", "-B", "t/work", "main"]).await.unwrap();
                match *ticket {
                    "page" => commit(&repo, &[("page.ts", "work")]).await,
                    "undo" => must(&repo, &["revert", "--no-edit", "-m", "1", merges.last().unwrap()]).await.unwrap(),
                    "move" => put(PACKAGE).await,
                    copy => put(copy).await,
                };
                must(&repo, &["checkout", "-q", "main"]).await.unwrap();
                must(&repo, &["merge", "-q", "--no-ff", "-m", "merged", "t/work"]).await.unwrap();
                merges.push(must(&repo, &["rev-parse", "main"]).await.unwrap());
            }
            // As a build step takes a change back; where later work is in the way, a builder does it.
            must(&repo, &["checkout", "-q", "-B", "t/undo", "main"]).await.unwrap();
            if must(&repo, &["revert", "--no-edit", "-m", "1", &merges[undone]]).await.is_err() {
                must(&repo, &["revert", "--abort"]).await.unwrap();
            }
            let back = put(leaves).await;
            let named = manifest_at(&repo, &back).await.unwrap();
            let says = shelf.refusal(&repo, &back, &named, Some(&merges[undone])).await.unwrap();
            assert_eq!(says.is_none(), stands, "row {row}: {tickets:?}, undone {undone}, leaves {leaves}: {says:?}");
        }
        fs::remove_dir_all(base).await.unwrap();
    }

    /// The owner works on a branch in the library's folder while tickets are released, joins main
    /// into it and then it into main: main's first parent is then their commit, not a release.
    #[tokio::test]
    async fn released_versions_stay_known_when_the_owner_merges_a_branch() {
        let (base, mut shelf) = shelf("merged").await;
        add(&base, &mut shelf, "petal", r#""shares":"petal","#, &[("petal/a.ts", "one")]).await;
        add(&base, &mut shelf, "shop", "", &[]).await;
        let repo = shelf.product("petal").unwrap().repo.clone();
        let dir = base.join("folder");
        let (from, to) = (repo.to_str().unwrap(), dir.to_str().unwrap());
        must(&base, &["clone", "-q", from, to]).await.unwrap();
        must(&dir, &["checkout", "-q", "-b", "mine"]).await.unwrap();
        commit(&dir, &[("petal/mine.ts", "half")]).await;
        let mut released = vec![must(&repo, &["rev-parse", "main"]).await.unwrap()];
        for text in ["two", "three"] {
            let ticket = commit(&repo, &[("petal/a.ts", text)]).await;
            release(&mut shelf, "petal", &ticket).await;
            released.push(ticket);
        }
        must(&dir, &["checkout", "-q", "main"]).await.unwrap();
        assert!(bring_up_to_date(&repo, &dir).await.unwrap());
        must(&dir, &["checkout", "-q", "mine"]).await.unwrap();
        must(&dir, &["merge", "-q", "--no-edit", "main"]).await.unwrap();
        must(&dir, &["checkout", "-q", "main"]).await.unwrap();
        must(&dir, &["merge", "-q", "mine"]).await.unwrap();
        let TakenIn::Took(joined) = bring_in(&repo, &dir, FROM_FOLDER).await.unwrap() else { panic!("not taken as it is") };
        release(&mut shelf, "petal", &joined).await;

        // Only a released copy is moved to the package, so each released one has to stay known.
        let known = async |at: &Path, commit: &str| git::rev(at, &kept_at(&folder_in(at, commit, "petal").await.unwrap().unwrap())).await.unwrap().is_some();
        released.push(joined.clone());
        for commit in &released {
            assert!(known(&repo, commit).await, "{commit}");
        }

        // Taken in elsewhere from that folder, which brings the history and not what was written down.
        let again = base.join("again");
        must(&base, &["clone", "-q", "--bare", "--single-branch", "-b", "main", to, again.to_str().unwrap()]).await.unwrap();
        assert!(!known(&again, &released[0]).await);
        keep_history(&again, &joined).await.unwrap();
        for commit in &released {
            assert!(known(&again, commit).await, "{commit}");
        }
        fs::remove_dir_all(base).await.unwrap();
    }
}
