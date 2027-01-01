//! A library given out as a package. A product has it by its number in package.json, and takes a
//! newer one by raising that number. A product that still holds a copy from before keeps it until
//! its one update ticket moves it to the package (`Shelf::moves_to`).
use super::updates::why;
use super::{Known, Shelf, kept_at};
use crate::Engine;
use crate::git::{self, git, must};
use crate::github::packages::{address_of, file_of, release_of, released_at, shared};
use anyhow::{Context, Result};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use domain::libraries::{CopyState, Libraries, Numbered};
use domain::versions::Number;
use std::path::{Path, PathBuf};
use store::Release;

/// What a library has published: its repository on GitHub, and those numbers, the newest first.
/// They stay there when the publishing stops, for the products that have the package.
pub(super) struct Given {
    pub repo: String,
    /// Every repository its package is or was in, under each name that one had.
    pub repos: Vec<String>,
    pub out: Vec<Release>,
    /// The person's switch is on. Only then does a product come to the package.
    pub on: bool,
    /// The trees of the numbers above the newest published one, which are not sent yet or held up.
    pub coming: Vec<String>,
}

impl Given {
    pub(super) fn release(&self, number: &str) -> Option<&Release> {
        self.out.iter().find(|r| r.name == number)
    }

    /// How many published numbers came after `number`.
    pub(super) fn behind(&self, number: &str) -> u32 {
        let had = Number::parse(number);
        u32::try_from(self.out.iter().filter(|r| Number::parse(&r.name) > had).count()).unwrap_or(u32::MAX)
    }

    fn address(&self, package: &str, release: &Release) -> String {
        let (repo, number) = (release.package_repo.as_ref().unwrap_or(&self.repo), &release.name);
        address_of(repo, package, number)
    }
}

/// The newest number there is of a package, and what installing it takes.
struct Latest {
    number: String,
    address: String,
    sha256: Option<String>,
}

/// A library as a package.json has it.
pub(super) struct Had {
    pub name: String,
    address: String,
    pub number: String,
}

impl Shelf {
    pub(super) fn given(&self, library: &str) -> Option<&Given> {
        self.product(library)?.given.as_ref().filter(|g| !g.out.is_empty())
    }

    /// Whether the releases of this repository are numbered and sent from this computer.
    fn published_here(&self, repo: &str) -> bool {
        self.products.iter().filter_map(|p| p.given.as_ref()).any(|g| !g.out.is_empty() && (g.repo == repo || g.repos.iter().any(|r| r == repo)))
    }

    /// The package of `library` that `commit` has: the lowest number, where package.json files differ.
    /// A library that is not published from here is known by the package's name alone.
    pub(super) async fn package_in(&self, repo: &Path, commit: &str, library: &str) -> Option<Had> {
        let of = self.given(library);
        let had = released_at(repo, commit).await.into_iter().filter_map(|(name, address)| {
            let (from, number) = release_of(&address)?;
            let its = match of {
                Some(g) => from == g.repo || g.repos.iter().any(|r| r == from),
                None => name == library && !self.published_here(from),
            };
            its.then(|| Had { number: number.to_owned(), name, address: address.clone() })
        });
        had.min_by_key(|h| Number::parse(&h.number))
    }

    /// The packages of libraries that are not published from here.
    pub(super) async fn outside_packages(&self, repo: &Path, commit: &str) -> Vec<String> {
        let all = released_at(repo, commit).await.into_iter();
        all.filter(|(n, address)| self.given(n).is_none() && release_of(address).is_some_and(|(from, _)| !self.published_here(from))).map(|d| d.0).collect()
    }

    /// The newest of a package that a product has: what was published from here, else what GitHub
    /// named at the last look. None: that is not known.
    fn latest(&self, library: &str, had: &Had) -> Option<Latest> {
        if let Some(given) = self.given(library) {
            let new = given.out.first()?;
            return Some(Latest { number: new.name.clone(), address: given.address(&had.name, new), sha256: new.package_sha256.clone() });
        }
        let (from, _) = release_of(&had.address)?;
        let new = self.outside.get(from)?;
        let sha256 = new.files.get(&file_of(&had.name, &new.number))?.clone();
        Some(Latest { number: new.number.clone(), address: address_of(from, &had.name, &new.number), sha256: Some(sha256) })
    }

    /// Where `commit` has `library`, `vendor/` or `node_modules/`, and the repository and tree of
    /// the version it has there.
    pub(super) async fn place(&self, repo: &Path, commit: &str, library: &str) -> (String, PathBuf, String) {
        if let Some(had) = self.package_in(repo, commit, library).await
            && let (Some(tree), Some(l)) = (self.given(library).and_then(|g| g.release(&had.number)?.package_tree.clone()), self.product(library))
        {
            return (format!("node_modules/{}", had.name), l.repo.clone(), tree);
        }
        let at = self.copy_at(repo, commit, library).await;
        (at.clone(), repo.to_owned(), format!("{commit}:{at}"))
    }

    /// The libraries published from here that `commit` has as packages.
    pub(super) async fn packages_in(&self, repo: &Path, commit: &str) -> Vec<String> {
        let mut found = vec![];
        for p in self.products.iter().filter(|p| self.given(&p.slug).is_some()) {
            if self.package_in(repo, commit, &p.slug).await.is_some() {
                found.push(p.slug.clone());
            }
        }
        found
    }

    /// The number that the copy in `commit` is to move to. None when it holds no copy, or the copy
    /// stays: the library is not being published, what is published is older than the copy, or
    /// the copy was changed by hand, which a move would lose.
    pub(super) async fn moves_to(&self, repo: &Path, commit: &str, library: &str) -> Result<Option<&Release>> {
        let (Some(given), Some(from)) = (self.given(library).filter(|g| g.on), self.product(library)) else { return Ok(None) };
        let named = self.used(repo, commit).await.contains(&from.slug);
        if !named || self.package_in(repo, commit, library).await.is_some() {
            return Ok(None);
        }
        let Some(copy) = self.copy_in(repo, commit, library).await? else { return Ok(None) };
        if git::rev(&from.repo, &kept_at(&copy)).await?.is_none() {
            return Ok(None);
        }
        let newer = self.newest(library).await?.as_ref() == Some(&copy) || given.coming.contains(&copy);
        Ok(given.out.first().filter(|out| out.package_tree.as_ref() == Some(&copy) || !newer))
    }

    /// How `commit` has a library: the number of its package, else the tree of its copy.
    pub(super) async fn holds(&self, repo: &Path, commit: &str, library: &str) -> Result<Option<String>> {
        match self.package_in(repo, commit, library).await {
            Some(had) => Ok(Some(had.number)),
            None => self.copy_in(repo, commit, library).await,
        }
    }

    /// The number a product with main at `commit` is to have: the newest published one, for a
    /// package and for a copy that is to move. None: there is nothing to give it.
    pub(super) async fn target(&self, repo: &Path, commit: &str, library: &str) -> Result<Option<String>> {
        Ok(match self.package_in(repo, commit, library).await {
            Some(had) => self.latest(library, &had).map(|l| l.number),
            None => self.moves_to(repo, commit, library).await?.map(|r| r.name.clone()),
        })
    }

    /// A commit on `main` with the package at its newest number: in every package.json and its lock
    /// file the address, and in the lock file also the number and checksum. Nothing else changes.
    pub(super) async fn raise(&self, repo: &Path, main: &str, library: &str, message: &str) -> Result<Option<String>> {
        let Some(had) = self.package_in(repo, main, library).await else { return Ok(None) };
        let Some(new) = self.latest(library, &had) else { return Ok(None) };
        if Number::parse(&had.number) >= Number::parse(&new.number) {
            return Ok(None);
        }
        let sum = new.sha256.as_deref().context("its checksum is not known")?;
        let bytes: Vec<u8> = (0..sum.len() / 2).filter_map(|i| u8::from_str_radix(sum.get(2 * i..2 * i + 2)?, 16).ok()).collect();
        let integrity = format!("sha256-{}", STANDARD.encode(bytes));
        let mut files = vec![];
        for line in must(repo, &["ls-tree", "-r", main]).await?.lines() {
            let Some((entry, file)) = line.split_once('\t') else { continue };
            if !matches!(file.rsplit('/').next(), Some("package.json" | "package-lock.json")) || file.split('/').any(|d| d == "node_modules" || d == "vendor") {
                continue;
            }
            let text = git(repo, &["show", &format!("{main}:{file}")]).await?.stdout;
            if text.contains(&had.address) {
                let mode = entry.split(' ').next().unwrap_or("100644").to_owned();
                files.push((mode, file.to_owned(), raised(&text, &had.address, &new.address, &new.number, &integrity)));
            }
        }
        let tree = git::with_files(repo, main, &files).await?;
        Ok(Some(must(repo, &["commit-tree", &tree, "-p", main, "-m", message]).await?))
    }

    /// What a builder is told to move `product` from its copy to the package.
    pub(super) async fn move_brief(&self, library: &str, work: &Path) -> Option<String> {
        let newest = &self.moves_to(work, "HEAD", library).await.ok()??.name;
        let (_, address) = self.address_for(work, "HEAD", library).await?;
        let name = self.product(library).map_or(library, |p: &Known| &p.name);
        Some(crate::brief::fill(crate::brief::MOVE, &[("library", name), ("slug", library), ("address", &address), ("number", newest)]))
    }

    /// The name and address of the package that a product at `commit` is to use: one it has, one
    /// its copy moves to, or that of a library it does not have yet. None: there is none for it.
    pub(super) async fn address_for(&self, repo: &Path, commit: &str, library: &str) -> Option<(String, String)> {
        let (given, product) = (self.given(library)?, self.product(library)?);
        let has = self.package_in(repo, commit, library).await.is_some();
        if !has && (!given.on || self.used(repo, commit).await.contains(library) && self.moves_to(repo, commit, library).await.ok()?.is_none()) {
            return None;
        }
        let newest = given.out.first()?;
        let name = shared(&product.repo, newest.commit_hash.as_deref()?).await?.name;
        Some((name.clone(), given.address(&name, newest)))
    }
}

/// What a page says of one product's use of one library.
pub(super) struct Shown {
    pub copy: CopyState,
    pub version: Option<String>,
    pub numbered: Option<Numbered>,
}

impl Shelf {
    /// By the version that runs, and by main where that does not have the library: merged is not
    /// running. None when neither has it.
    pub(super) async fn shown(&self, p: &Known, library: &str) -> Option<Shown> {
        for commit in p.released.iter().chain(&p.main) {
            if let Some(had) = self.package_in(&p.repo, commit, library).await {
                let behind = self.given(library).map_or(0, |g| g.behind(&had.number));
                let copy = if behind == 0 { CopyState::Newest } else { CopyState::Older };
                return Some(Shown { copy, version: Some(had.number), numbered: Some(Numbered { behind, why: None, ticket: None }) });
            }
            if self.used(&p.repo, commit).await.contains(library) {
                let copy = if self.find(library).await.is_some() { CopyState::Copy } else { CopyState::Gone };
                return Some(Shown { copy, version: None, numbered: None });
            }
        }
        None
    }

    /// What else the content of a version of `library` goes by: its tree, and every published
    /// number with that tree, as when a library goes back to what it was.
    pub(super) fn same_as(&self, library: &str, version: &str) -> Vec<String> {
        let Some(given) = self.given(library) else { return vec![] };
        let tree = given.release(version).and_then(|r| r.package_tree.as_deref()).unwrap_or(version);
        let numbers = given.out.iter().filter(|r| r.package_tree.as_deref() == Some(tree)).map(|r| r.name.clone());
        numbers.chain([tree.to_owned()]).collect()
    }
}

impl Engine {
    /// Says for each package that is behind why it is: by the product's update ticket.
    pub(super) async fn say_why(&self, shelf: &Shelf, slug: &str, page: &mut Libraries) -> Result<()> {
        let filed = self.filed(&self.store.products().await?).await?;
        let of = |key: &str| shelf.products.iter().find(|p| p.key == key).map(|p| p.slug.as_str());
        let uses = page.uses.iter_mut().map(|u| (Some(slug), Some(u.slug.as_str()), &mut u.numbered));
        let users = page.used_by.iter_mut().map(|u| (of(&u.key), Some(slug), &mut u.numbered));
        let watched = page.products.iter_mut().map(|u| (of(&u.key), Some(slug), &mut u.numbered));
        for (product, library, numbered) in uses.chain(users).chain(watched) {
            let (Some(product), Some(library), Some(n)) = (product, library, numbered.as_mut().filter(|n| n.behind > 0)) else { continue };
            let (Some(p), Some(newest)) = (shelf.product(product), shelf.given(library).and_then(|g| g.out.first())) else { continue };
            let mine = filed.iter().filter(|f| f.product == product && f.library == library);
            let main = shelf.package_in(&p.repo, "main", library).await.map(|h| h.number);
            let also = shelf.same_as(library, &newest.name);
            let (why, ticket) = why(mine, &newest.name, &also, main.as_deref() == Some(&newest.name));
            n.why = why.map(str::to_owned);
            if let Some(id) = ticket {
                n.ticket = Some(self.store.ticket(id).await?.key);
            }
        }
        for u in page.packages.iter_mut().filter(|u| u.newest.as_ref().is_some_and(|n| *n != u.version)) {
            let (Some(p), Some(newest)) = (shelf.product(slug), &u.newest) else { continue };
            let mine = filed.iter().filter(|f| f.product == slug && f.library == u.name);
            let main = shelf.package_in(&p.repo, "main", &u.name).await.map(|h| h.number);
            let (why, ticket) = why(mine, newest, &[], main.as_ref() == Some(newest));
            u.why = why.map(str::to_owned);
            if let Some(id) = ticket {
                u.ticket = Some(self.store.ticket(id).await?.key);
            }
        }
        Ok(())
    }
}

/// `text` of a package.json or lock file with the address `old` raised to `new`.
fn raised(text: &str, old: &str, new: &str, number: &str, integrity: &str) -> String {
    let mut lines: Vec<String> = text.split('\n').map(str::to_owned).collect();
    let resolved = |l: &String| l.contains("\"resolved\"") && l.contains(old);
    for i in (0..lines.len()).filter(|&i| resolved(&lines[i])).collect::<Vec<_>>() {
        // npm writes an entry's number just before its address, and the checksum just after.
        for (at, key, value) in [(i.wrapping_sub(1), "\"version\": \"", number), (i + 1, "\"integrity\": \"", integrity)] {
            if let Some(line) = lines.get_mut(at)
                && let Some(start) = line.find(key)
            {
                let end = if line.trim_end().ends_with(',') { "\"," } else { "\"" };
                *line = format!("{}{key}{value}{end}", &line[..start]);
            }
        }
    }
    lines.join("\n").replace(old, new)
}
