//! Libraries: what is shared, whether a product's copy is a released version, and who uses what.
//! A version of a copy is its Git tree, so there are no version numbers.
use crate::git::{self, must};
use crate::{Engine, manifest};
use anyhow::Result;
use domain::libraries::{CopyState, Libraries, LibraryUser, UsedLibrary, is_folder, is_slug};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::Duration;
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
    /// Its tagged versions, the highest first: each number and its commit.
    versions: Vec<(String, String)>,
    given: Option<packaged::Given>,
}

/// Where the released versions of one library come from.
enum From<'a> {
    /// The product, with the folder it shares in what it released.
    Product(&'a Known, &'a str, String),
    /// The copy that came with mandalia, for a library that is not a product here.
    Template(PathBuf),
}

/// The libraries this computer has.
struct Shelf {
    products: Vec<Known>,
    /// The template, whose `vendor` holds what came with mandalia.
    template: PathBuf,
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

    /// The copies of libraries `commit` holds: each library's name and folder. mandalia itself, which has
    /// `release/auto.mjs`, also has them where a new product and its pages need them, without naming them.
    async fn copies(&self, repo: &Path, commit: &str) -> BTreeSet<(String, String)> {
        let named = manifest_at(repo, commit).await.map(|m| m.libraries).unwrap_or_default();
        let mut found: BTreeSet<_> = named.into_iter().map(|n| (self.known_as(&n).to_owned(), format!("vendor/{n}"))).collect();
        let own = ["release/auto.mjs", "template/vendor/", "web/vendor/"];
        let listed = must(repo, &[&["ls-tree", "--name-only", commit, "--"][..], &own].concat()).await.unwrap_or_default();
        if listed.lines().any(|l| l == own[0]) {
            let folders = listed.lines().filter_map(|at| Some((at.strip_prefix(own[1]).or_else(|| at.strip_prefix(own[2]))?, at)));
            found.extend(folders.filter(|(n, _)| is_slug(n)).map(|(n, at)| (self.known_as(n).to_owned(), at.to_owned())));
        }
        found
    }

    /// The libraries `commit` has a copy of, or names.
    async fn used(&self, repo: &Path, commit: &str) -> BTreeSet<String> {
        self.copies(repo, commit).await.into_iter().map(|(name, _)| name).collect()
    }

    /// The folders where `commit` keeps `library`; where it would go when it has none.
    async fn places(&self, repo: &Path, commit: &str, library: &str) -> Vec<String> {
        let found: Vec<String> = self.copies(repo, commit).await.into_iter().filter(|(n, _)| n == self.known_as(library)).map(|(_, at)| at).collect();
        if found.is_empty() { vec![format!("vendor/{library}")] } else { found }
    }

    /// The tree of the copy of `library` in `commit`. Of several, one that is not `want` speaks for all.
    async fn copy_in(&self, repo: &Path, commit: &str, library: &str, want: &str) -> Result<Option<String>> {
        let mut found = None;
        for at in self.places(repo, commit, library).await {
            match folder_in(repo, commit, &at).await? {
                Some(tree) if tree != want => return Ok(Some(tree)),
                tree => found = found.or(tree),
            }
        }
        Ok(found)
    }

    fn product(&self, slug: &str) -> Option<&Known> {
        self.products.iter().find(|p| p.slug == slug || p.names.iter().any(|n| n == slug))
    }

    /// The product wins over the copy that came with mandalia.
    async fn find(&self, slug: &str) -> Option<From<'_>> {
        if let Some(p) = self.product(slug)
            && let Some(released) = &p.released
            && let Some(folder) = manifest_at(&p.repo, released).await.and_then(|m| m.shares)
        {
            return Some(From::Product(p, released, folder));
        }
        let came = self.template.join("vendor").join(slug);
        (is_slug(slug) && came.is_dir()).then_some(From::Template(came))
    }

    /// The libraries among `named` that `slug` can note work for: each is a product here that
    /// shares something. One that only came with mandalia has no backlog.
    async fn with_backlog(&self, slug: &str, named: Vec<String>) -> Vec<String> {
        let mut found = BTreeSet::new();
        for library in named {
            if self.known_as(&library) != slug && matches!(self.find(&library).await, Some(From::Product(..))) {
                // A builder may call it by any name it has had.
                found.extend(self.product(&library).into_iter().flat_map(|p| p.names.clone()));
            }
        }
        found.into_iter().collect()
    }

    async fn compare(&self, from: Option<&From<'_>>, copy: Option<&str>) -> Result<CopyState> {
        let Some(from) = from else { return Ok(CopyState::Gone) };
        let Some(copy) = copy else { return Ok(CopyState::Changed) };
        Ok(match from {
            From::Product(p, released, folder) => {
                if folder_in(&p.repo, released, folder).await?.as_deref() == Some(copy) {
                    CopyState::Newest
                } else if git::rev(&p.repo, &kept_at(copy)).await?.is_some() {
                    CopyState::Older
                } else {
                    CopyState::Changed
                }
            }
            // Only this one version of it is known, so another one is taken to be older.
            From::Template(dir) => {
                if git::tree_of(dir).await? == copy {
                    CopyState::Newest
                } else {
                    CopyState::Older
                }
            }
        })
    }

    /// The number of the library's version whose shared folder is the tree `copy`.
    async fn number_of(&self, library: &str, copy: Option<&str>) -> Result<Option<String>> {
        let (Some(l), Some(copy)) = (self.product(library), copy) else { return Ok(None) };
        for (number, commit) in &l.versions {
            if let Some(folder) = shared_at(&l.repo, commit).await
                && folder_in(&l.repo, commit, &folder).await?.as_deref() == Some(copy)
            {
                return Ok(Some(number.clone()));
            }
        }
        Ok(None)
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

    /// Why `commit` of the product `slug` may not stand as it is, in words for the person. None when it may.
    async fn refusal(&self, slug: &str, repo: &Path, commit: &str, m: &manifest::Manifest) -> Result<Option<String>> {
        if let Some(folder) = &m.shares
            && folder_in(repo, commit, folder).await?.is_none()
        {
            return Ok(Some(format!("mandalia.json shares the folder {folder}, which is not in the product.")));
        }
        let main = manifest_at(repo, "main").await.map(|m| m.libraries).unwrap_or_default();
        for name in &m.libraries {
            if self.known_as(name) == slug {
                return Ok(Some(format!("mandalia.json names {name} under \"libraries\", which is this product itself. A product cannot use itself.")));
            }
            let at = format!("vendor/{name}");
            let copy = folder_in(repo, commit, &at).await?;
            // What main already has, untouched, stays usable when there is nothing whole to compare with.
            let kept = main.contains(name) && copy.is_some() && folder_in(repo, "main", &at).await? == copy;
            let from = self.find(name).await;
            let called = self.product(name).map_or(name.as_str(), |p| &p.name);
            if from.is_none() && !kept {
                return Ok(Some(match self.product(name) {
                    Some(_) => format!("{called} shares nothing yet, so it cannot be used as a library. It needs \"shares\" in its mandalia.json, in a finished version."),
                    None => format!("mandalia.json names the library {name}, and there is no library with that name on this computer."),
                }));
            }
            if self.reaches(self.known_as(name), slug).await {
                return Ok(Some(format!("{called} already uses this product, so using {called} would go in a circle.")));
            }
            if copy.is_none() {
                return Ok(Some(format!("{at} is missing. It must be a copy of the library {called}, taken from /in/libraries/{name}.")));
            }
            let changed = match self.compare(from.as_ref(), copy.as_deref()).await? {
                CopyState::Changed => true,
                CopyState::Older => matches!(from, Some(From::Template(_))) && !kept,
                CopyState::Newest | CopyState::Gone => false,
            };
            if changed {
                return Ok(Some(format!("{at} is not the same as any released version of {called}: change it in {called}, not here. To put it right, replace {at} with /in/libraries/{name}.")));
            }
        }
        // mandalia's other copies, which nothing names.
        for (name, at) in self.copies(repo, commit).await {
            let copy = folder_in(repo, commit, &at).await?;
            if at.starts_with("vendor/") || folder_in(repo, "main", &at).await? == copy {
                continue;
            }
            if let Some(from @ From::Product(p, ..)) = self.find(&name).await
                && self.compare(Some(&from), copy.as_deref()).await? == CopyState::Changed
            {
                let called = &p.name;
                return Ok(Some(format!("{at} is not the same as any released version of {called}: change it in {called}, not here. To put it right, replace {at} with /in/libraries/{name}.")));
            }
        }
        Ok(None)
    }

    /// What the page of the product `slug` says.
    async fn page(&self, slug: &str) -> Result<Libraries> {
        let Some(this) = self.product(slug) else { return Ok(Libraries::default()) };
        let shared = self.find(slug).await;
        let mut page = Libraries { shares: matches!(shared, Some(From::Product(..))), ..Libraries::default() };
        for p in &self.products {
            let Some(main) = &p.main else { continue };
            let mut named = self.used(&p.repo, main).await;
            named.extend(self.packages_in(&p.repo, main).await);
            for name in &named {
                if p.slug != this.slug && name != slug {
                    continue;
                }
                let Some(packaged::Shown { copy, version, numbered, .. }) = self.shown(p, name).await? else { continue };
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

    /// The short names that may be libraries: the products here and what came with mandalia.
    async fn names(&self) -> Result<BTreeSet<String>> {
        let mut names: BTreeSet<String> = self.products.iter().flat_map(|p| p.names.clone()).collect();
        if let Ok(mut came) = fs::read_dir(self.template.join("vendor")).await {
            while let Some(e) = came.next_entry().await? {
                names.extend(e.file_name().into_string().ok().filter(|n| is_slug(n)));
            }
        }
        Ok(names)
    }

    /// Each of those libraries once, by its one name.
    async fn each(&self) -> Result<BTreeSet<String>> {
        Ok(self.names().await?.iter().map(|n| self.known_as(n).to_owned()).collect())
    }

    /// Puts the released shared folder of a library into the new folder `dest`, if it is one.
    async fn put(&self, name: &str, dest: &Path) -> Result<()> {
        match self.find(name).await {
            None => {}
            Some(From::Product(p, released, folder)) => {
                if let Some(tree) = folder_in(&p.repo, released, &folder).await? {
                    git::export(&p.repo, &tree, dest).await?;
                }
            }
            Some(From::Template(from)) => {
                if let Some(to) = dest.parent() {
                    fs::create_dir_all(to).await?;
                }
                let (from, dest) = (crate::steps::path(&from)?, crate::steps::path(dest)?);
                anyhow::ensure!(crate::run::run("cp", &["-r", from, dest], Duration::from_secs(60)).await?.ok, "it could not be copied");
            }
        }
        Ok(())
    }

    /// The files a new product starts with: the template, with the newest released copy of each library
    /// that is a product here in place of the one that came with it.
    async fn start(&self, work: &Path, slug: &str, name: &str) -> Result<()> {
        crate::products::from_template(&self.template, work, slug, name).await?;
        for library in manifest::load(work).await?.libraries {
            // The library itself, made anew: it does not use itself, and keeps what came as its own.
            if self.known_as(&library) == self.known_as(slug) {
                let at = work.join("mandalia.json");
                let text = fs::read_to_string(&at).await?;
                fs::write(&at, text.replace(&format!("  \"libraries\": [\"{library}\"],\n"), "")).await?;
            } else if let Some(From::Product(p, released, folder)) = self.find(&library).await
                && let Some(tree) = folder_in(&p.repo, released, &folder).await?
            {
                let dest = work.join("vendor").join(&library);
                if dest.exists() {
                    fs::remove_dir_all(&dest).await?;
                }
                git::export(&p.repo, &tree, &dest).await?;
            }
        }
        Ok(())
    }

    /// Puts the released shared folder of each library, but not of `but`, into `to`.
    async fn lay_out(&self, to: &Path, but: &str) -> Result<()> {
        for name in self.names().await?.iter().filter(|n| self.known_as(n) != self.known_as(but)) {
            let dest = to.join(name);
            // One library that cannot be read does not stop the work on every product.
            if let Err(why) = self.put(name, &dest).await {
                eprintln!("the library {name}: {why:#}");
                let _ = fs::remove_dir_all(&dest).await;
            }
        }
        Ok(())
    }
}

impl Engine {
    async fn shelf(&self) -> Result<Shelf> {
        let (mut products, published) = (vec![], self.store.published().await?);
        for p in self.store.products().await?.into_iter().map(|c| c.product) {
            let all = self.store.numbered(p.id).await?;
            let versions = all.iter().filter(|r| !r.package_only).filter_map(|r| Some((r.name.clone(), r.commit_hash.clone()?))).collect();
            let at = p.github_url.as_deref().and_then(|u| u.strip_prefix("https://github.com/")).or_else(|| all.iter().find_map(|r| r.package_repo.as_deref())).map(str::to_owned);
            let coming = all.iter().take_while(|r| r.package_sent_at.is_none()).filter_map(|r| r.package_tree.clone()).collect();
            let on = published.iter().any(|(slug, _)| *slug == p.slug);
            let given = at.map(|repo| packaged::Given { repo, out: all.into_iter().filter(|r| r.package_sent_at.is_some()).collect(), on, coming });
            let (slug, names) = (p.home().to_owned(), p.slugs().map(str::to_owned).collect());
            products.push(Known { repo: self.repo(&slug), slug, names, key: p.key, name: p.name, main: p.main_commit, released: p.released_commit, versions, given });
        }
        Ok(Shelf { products, template: self.config.template.clone() })
    }

    /// Writes the files a new product starts with into `work`.
    pub(crate) async fn start_files(&self, work: &Path, p: &store::Product) -> Result<()> {
        self.shelf().await?.start(work, &p.slug, &p.name).await
    }

    /// The libraries with a backlog here that a ticket's work uses, on main or in `work`.
    pub(crate) async fn library_backlogs(&self, p: &store::Product, work: &Path) -> Result<Vec<String>> {
        let (shelf, repo) = (self.shelf().await?, self.repo(p.home()));
        let mut named: Vec<String> = shelf.used(&repo, "main").await.into_iter().collect();
        named.extend(manifest::load(work).await.map(|m| m.libraries).unwrap_or_default());
        named.extend(shelf.packages_in(&repo, "main").await);
        Ok(shelf.with_backlog(p.home(), named).await)
    }

    pub(crate) async fn library_refusal(&self, slug: &str, commit: &str, m: &manifest::Manifest) -> Result<Option<String>> {
        self.shelf().await?.refusal(slug, &self.repo(slug), commit, m).await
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
    use domain::results::{self, BuildAnswer};

    /// A folder for one test, with a template that has nothing in it yet.
    pub(super) async fn shelf(test: &str) -> (PathBuf, Shelf) {
        git::prepare().await.unwrap();
        let base = std::env::temp_dir().join(format!("mandalia-library-{test}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base).await;
        fs::create_dir_all(base.join("template")).await.unwrap();
        let shelf = Shelf { products: vec![], template: base.join("template") };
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
        shelf.products.push(Known { names: vec![slug.into()], slug: slug.into(), key, name, repo, main: Some(head.clone()), released: Some(head), versions: vec![], given: None });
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
        shelf.refusal(slug, repo, &head, &manifest::read(&manifest).unwrap()).await.unwrap()
    }

    pub(super) const USES_PETAL: &str = r#""libraries":["petal"],"#;

    #[tokio::test]
    async fn a_renamed_library_is_used_by_its_old_name_and_by_its_new_one() {
        let (base, mut shelf) = shelf("renamed").await;
        add(&base, &mut shelf, "petal", r#""shares":"petal","#, &[("petal/a.ts", "a")]).await;
        add(&base, &mut shelf, "shop", "", &[]).await;
        shelf.products[0].names = vec!["bloom".into(), "petal".into()];
        for (named, at) in [("petal", "vendor/petal/a.ts"), ("bloom", "vendor/bloom/a.ts")] {
            let uses = format!(r#""libraries":["{named}"],"#);
            assert_eq!(said(&shelf, "shop", &uses, &[(at, "a")]).await, None, "{named}");
            let repo = shelf.product("shop").unwrap().repo.clone();
            let head = must(&repo, &["rev-parse", "t/1"]).await.unwrap();
            assert_eq!(shelf.used(&repo, &head).await, BTreeSet::from(["petal".to_owned()]), "{named}");
            assert!(shelf.places(&repo, &head, "petal").await.contains(&at.trim_end_matches("/a.ts").to_owned()), "{named}");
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
        write(&shelf.template.join("vendor/kit/k.ts"), "came").await;
        let named = ["petal", "plain", "kit", "shop", "petal", "nothing"].map(str::to_owned).to_vec();
        let libraries = shelf.with_backlog("shop", named).await;
        assert_eq!(libraries, ["petal"]);
        let answer = |more: &str| format!(r#"{{"outcome":"done","summary":"s","plain_summary":"p","discovered":[{{"title":"t","body":"b"{more}}}]}}"#);
        let noticed = |more: &str| results::read::<BuildAnswer>(&answer(more), 0, &libraries, &Default::default()).map(|a| a.discovered[0].product.clone());
        assert_eq!(noticed(r#","product":"petal""#), Ok(Some("petal".into())));
        assert_eq!(noticed(""), Ok(None));
        for other in ["plain", "kit", "shop", ""] {
            let why = noticed(&format!(r#","product":"{other}""#)).unwrap_err();
            assert!(why[0].contains("not a library"), "{why:?}");
        }
        assert!(results::filing_rule(&libraries).contains(": petal,"));
        let _ = fs::remove_dir_all(base).await;
    }

    #[tokio::test]
    async fn a_library_must_exist_share_something_and_not_go_in_a_circle() {
        let (base, mut shelf) = shelf("names").await;
        add(&base, &mut shelf, "petal", r#""shares":"petal","#, &[("petal/a.ts", "a")]).await;
        add(&base, &mut shelf, "plain", "", &[]).await;
        add(&base, &mut shelf, "shop", "", &[]).await;
        let copy = [("vendor/petal/a.ts", "a")];

        // Left out, and used as it should be.
        assert_eq!(said(&shelf, "shop", "", &[]).await, None);
        assert_eq!(said(&shelf, "shop", USES_PETAL, &copy).await, None);

        let no = |why: Option<String>, words: &str| assert!(why.as_deref().is_some_and(|w| w.contains(words)), "{words}: {why:?}");
        no(said(&shelf, "shop", r#""libraries":["nothing"],"#, &[]).await, "no library with that name");
        no(said(&shelf, "shop", r#""libraries":["plain"],"#, &[]).await, "Plain shares nothing");
        no(said(&shelf, "shop", r#""libraries":["shop"],"#, &[]).await, "cannot use itself");
        no(said(&shelf, "shop", USES_PETAL, &[]).await, "vendor/petal is missing");
        no(said(&shelf, "shop", r#""shares":"kit","#, &[]).await, "shares the folder kit");
        for bad in [r#""libraries":["../x"],"#, r#""shares":"../x","#, r#""shares":"","#] {
            assert!(manifest::read(&file(bad)).is_err(), "{bad}");
        }

        // Through a third one too: mid uses petal, petal would use top, and top uses mid.
        add(&base, &mut shelf, "mid", r#""shares":"mid","libraries":["petal"],"#, &[("mid/m.ts", "m")]).await;
        add(&base, &mut shelf, "top", r#""shares":"top","libraries":["mid"],"#, &[("top/t.ts", "t")]).await;
        no(said(&shelf, "petal", r#""shares":"petal","libraries":["top"],"#, &[("vendor/top/t.ts", "t")]).await, "circle");
        no(said(&shelf, "petal", r#""shares":"petal","libraries":["mid"],"#, &[("vendor/mid/m.ts", "m")]).await, "circle");
        fs::remove_dir_all(base).await.unwrap();
    }

    #[tokio::test]
    async fn a_new_product_starts_with_the_newest_library() {
        let (base, mut shelf) = shelf("start").await;
        let template = shelf.template.clone();
        write(&template.join("vendor/petal/a.ts"), "came").await;
        write(&template.join("vendor/petal/old.ts"), "came").await;
        write(
            &template.join("mandalia.json"),
            "{\"schema\":1,\n  \"libraries\": [\"petal\"],\n\"checks\":[{\"name\":\"t\",\"run\":\"t\"}],\"run\":{\"command\":\"c\",\"health\":\"/h\",\"pages\":\"dist\"}}",
        )
        .await;
        for file in ["index.html", "package.json", "package-lock.json", "README.md"] {
            write(&template.join(file), "PRODUCT_NAME").await;
        }
        let start = async |shelf: &Shelf, slug: &str| {
            let work = base.join(format!("new-{slug}"));
            let _ = fs::remove_dir_all(&work).await;
            fs::create_dir_all(&work).await.unwrap();
            shelf.start(&work, slug, "Shop").await.unwrap();
            work
        };
        let a = async |work: PathBuf| fs::read_to_string(work.join("vendor/petal/a.ts")).await.unwrap();

        // Not a product here: the copy that came with mandalia.
        assert_eq!(a(start(&shelf, "one").await).await, "came");

        // A product here: what it released last, not what is newer on main, and nothing left of the old copy.
        add(&base, &mut shelf, "petal", r#""shares":"petal","#, &[("petal/a.ts", "released")]).await;
        let repo = shelf.product("petal").unwrap().repo.clone();
        shelf.products[0].main = Some(commit(&repo, &[("petal/a.ts", "not released")]).await);
        let work = start(&shelf, "two").await;
        assert!(!work.join("vendor/petal/old.ts").exists() && !work.join("vendor/petal.index").exists());
        assert_eq!(a(work).await, "released");

        // The library made anew does not name itself.
        let work = start(&shelf, "petal").await;
        assert!(manifest::load(&work).await.unwrap().libraries.is_empty());
        let _ = fs::remove_dir_all(base).await;
    }

    #[tokio::test]
    async fn a_changed_copy_of_a_library_is_refused() {
        let (base, mut shelf) = shelf("copies").await;
        add(&base, &mut shelf, "petal", r#""shares":"petal","#, &[("petal/a.ts", "one"), ("petal/deep/b.ts", "b")]).await;
        add(&base, &mut shelf, "shop", "", &[]).await;
        // A second released version, and work after it that is not released.
        let repo = shelf.product("petal").unwrap().repo.clone();
        let released = commit(&repo, &[("petal/a.ts", "two")]).await;
        let unreleased = commit(&repo, &[("petal/a.ts", "three")]).await;
        release(&mut shelf, "petal", &released).await;
        shelf.products.iter_mut().find(|p| p.slug == "petal").unwrap().main = Some(unreleased);

        let copy = |a: &'static str| [("vendor/petal/a.ts", a), ("vendor/petal/deep/b.ts", "b")];
        assert_eq!(said(&shelf, "shop", USES_PETAL, &copy("two")).await, None);
        assert_eq!(said(&shelf, "shop", USES_PETAL, &copy("one")).await, None, "an older copy is fine");
        let added = [("vendor/petal/a.ts", "two"), ("vendor/petal/deep/b.ts", "b"), ("vendor/petal/mine.ts", "x")];
        for files in [&copy("by hand")[..], &copy("three"), &added] {
            let why = said(&shelf, "shop", USES_PETAL, files).await.unwrap();
            assert!(why.contains("change it in Petal, not here"), "{why}");
        }

        // What a step is given is exactly the released folder, and a copy of it passes.
        let to = base.join("in");
        shelf.lay_out(&to, "shop").await.unwrap();
        assert_eq!(fs::read_to_string(to.join("petal/a.ts")).await.unwrap(), "two");
        assert!(!to.join("petal.index").exists() && !to.join("shop").exists());
        assert_eq!(git::tree_of(&to.join("petal")).await.unwrap(), folder_in(&repo, "main~1", "petal").await.unwrap().unwrap());

        // The library moves what it shares. A copy from before is still a released one; what the new
        // folder held before it was shared is not.
        add(&base, &mut shelf, "kit", r#""shares":"kit","#, &[("kit/k.ts", "first"), ("lib/k.ts", "private")]).await;
        let kit = shelf.product("kit").unwrap().repo.clone();
        let second = commit(&kit, &[("kit/k.ts", "second")]).await;
        release(&mut shelf, "kit", &second).await;
        must(&kit, &["rm", "-r", "-q", "lib"]).await.unwrap();
        must(&kit, &["mv", "kit", "lib"]).await.unwrap();
        commit(&kit, &[("mandalia.json", &file(r#""shares":"lib","#))]).await;
        let moved = commit(&kit, &[("lib/k.ts", "third")]).await;
        release(&mut shelf, "kit", &moved).await;
        for text in ["first", "second", "third"] {
            assert_eq!(said(&shelf, "shop", r#""libraries":["kit"],"#, &[("vendor/kit/k.ts", text)]).await, None, "{text}");
        }
        assert!(said(&shelf, "shop", r#""libraries":["kit"],"#, &[("vendor/kit/k.ts", "private")]).await.is_some());

        // The page says how old each copy is, and who uses the library.
        let shop = shelf.product("shop").unwrap().repo.clone();
        let head = commit(&shop, &[("mandalia.json", &file(USES_PETAL)), ("vendor/petal/a.ts", "one"), ("vendor/petal/deep/b.ts", "b")]).await;
        shelf.products.iter_mut().find(|p| p.slug == "shop").unwrap().main = Some(head);
        let uses = shelf.page("shop").await.unwrap().uses;
        assert_eq!(uses.iter().map(|u| (u.name.as_str(), u.copy)).collect::<Vec<_>>(), [("Petal", CopyState::Older)]);
        let page = shelf.page("petal").await.unwrap();
        assert!(page.shares && page.uses.is_empty());
        assert_eq!(page.used_by.iter().map(|u| (u.name.as_str(), u.copy)).collect::<Vec<_>>(), [("Shop", CopyState::Older)]);

        // By number where the copy is that of a tagged version.
        assert_eq!((uses[0].version.as_deref(), page.used_by[0].version.as_deref()), (None, None));
        let petal = shelf.products.iter_mut().find(|p| p.slug == "petal").unwrap();
        petal.versions = vec![("0.2.0".into(), released.clone()), ("0.1.0".into(), must(&repo, &["rev-parse", &format!("{released}~1")]).await.unwrap())];
        assert_eq!(shelf.page("shop").await.unwrap().uses[0].version.as_deref(), Some("0.1.0"));
        assert_eq!(shelf.page("petal").await.unwrap().used_by[0].version.as_deref(), Some("0.1.0"));

        // The library is removed: the copy it left goes on working, and may still not be changed.
        shelf.products.retain(|p| p.slug != "petal");
        assert_eq!(said(&shelf, "shop", USES_PETAL, &[]).await, None);
        assert!(said(&shelf, "shop", USES_PETAL, &copy("by hand")).await.is_some());
        assert_eq!(shelf.page("shop").await.unwrap().uses[0].copy, CopyState::Gone);

        // The copy that came with mandalia takes its place, and the product wins when both are there.
        write(&shelf.template.join("vendor/petal/a.ts"), "came").await;
        assert!(said(&shelf, "shop", USES_PETAL, &[("vendor/petal/a.ts", "came"), ("vendor/petal/deep/b.ts", "b")]).await.is_some());
        fs::remove_file(shop.join("vendor/petal/deep/b.ts")).await.unwrap();
        assert_eq!(said(&shelf, "shop", USES_PETAL, &[("vendor/petal/a.ts", "came")]).await, None);
        assert!(said(&shelf, "shop", USES_PETAL, &[("vendor/petal/a.ts", "by hand")]).await.is_some());
        let came = base.join("came");
        shelf.lay_out(&came, "shop").await.unwrap();
        assert_eq!(fs::read_to_string(came.join("petal/a.ts")).await.unwrap(), "came");
        add(&base.join("again"), &mut shelf, "petal", r#""shares":"petal","#, &[("petal/a.ts", "new")]).await;
        assert!(said(&shelf, "shop", USES_PETAL, &[("vendor/petal/a.ts", "came")]).await.is_some());
        fs::remove_dir_all(base).await.unwrap();
    }

    /// The owner works on a branch in the library's folder while tickets are released, joins main
    /// into it and then it into main: main's first parent is then their commit, not a release.
    #[tokio::test]
    async fn released_copies_stay_fine_when_the_owner_merges_a_branch() {
        let (base, mut shelf) = shelf("merged").await;
        add(&base, &mut shelf, "petal", r#""shares":"petal","#, &[("petal/a.ts", "one")]).await;
        add(&base, &mut shelf, "shop", "", &[]).await;
        let repo = shelf.product("petal").unwrap().repo.clone();
        let dir = base.join("folder");
        let (from, to) = (repo.to_str().unwrap(), dir.to_str().unwrap());
        must(&base, &["clone", "-q", from, to]).await.unwrap();
        must(&dir, &["checkout", "-q", "-b", "mine"]).await.unwrap();
        commit(&dir, &[("petal/mine.ts", "half")]).await;
        for text in ["two", "three"] {
            let ticket = commit(&repo, &[("petal/a.ts", text)]).await;
            release(&mut shelf, "petal", &ticket).await;
        }
        must(&dir, &["checkout", "-q", "main"]).await.unwrap();
        assert!(bring_up_to_date(&repo, &dir).await.unwrap());
        must(&dir, &["checkout", "-q", "mine"]).await.unwrap();
        must(&dir, &["merge", "-q", "--no-edit", "main"]).await.unwrap();
        must(&dir, &["checkout", "-q", "main"]).await.unwrap();
        must(&dir, &["merge", "-q", "mine"]).await.unwrap();
        let TakenIn::Took(joined) = bring_in(&repo, &dir, FROM_FOLDER).await.unwrap() else { panic!("not taken as it is") };
        release(&mut shelf, "petal", &joined).await;

        for text in ["one", "two", "three"] {
            assert_eq!(said(&shelf, "shop", USES_PETAL, &[("vendor/petal/a.ts", text)]).await, None, "{text}");
        }
        // What the owner had on the way was never released.
        let half = [("vendor/petal/a.ts", "one"), ("vendor/petal/mine.ts", "half")];
        assert!(said(&shelf, "shop", USES_PETAL, &half).await.is_some());

        // Taken in elsewhere from that folder, which brings the history and not what was written down.
        let again = base.join("again");
        must(&base, &["clone", "-q", "--bare", "--single-branch", "-b", "main", to, again.to_str().unwrap()]).await.unwrap();
        keep_history(&again, &joined).await.unwrap();
        shelf.products.iter_mut().find(|p| p.slug == "petal").unwrap().repo = again;
        for text in ["one", "two", "three"] {
            let said = said(&shelf, "shop", USES_PETAL, &[("vendor/petal/a.ts", text)]).await;
            assert_eq!(said, None, "{text}");
        }
        assert!(said(&shelf, "shop", USES_PETAL, &[("vendor/petal/a.ts", "by hand")]).await.is_some());
        fs::remove_dir_all(base).await.unwrap();
    }
}
