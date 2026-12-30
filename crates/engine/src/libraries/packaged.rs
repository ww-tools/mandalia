//! A library given out as a package. A product has it by its number in package.json, where a copy
//! has it by its tree, and takes a newer one by raising that number. While such a library is being
//! published, a copy of it counts as older, so that the product's one update ticket moves it to the
//! package (`Shelf::moves_to`). Otherwise a copy is kept up to date as a copy.
use super::updates::why;
use super::{Known, Shelf, manifest_at};
use crate::Engine;
use crate::git::{self, git, must};
use crate::github::packages::{file_of, release_of, released_at, shared};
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
        format!("https://github.com/{repo}/releases/download/v{number}/{}", file_of(package, number))
    }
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

    /// The package of `library` that `commit` has: the lowest number, where package.json files differ.
    /// A library that is no longer here is known by the package's name alone.
    pub(super) async fn package_in(&self, repo: &Path, commit: &str, library: &str) -> Option<Had> {
        let of = self.given(library);
        if of.is_none() && self.product(library).is_some() {
            return None;
        }
        let had = released_at(repo, commit).await.into_iter().filter_map(|(name, address)| {
            let (from, number) = release_of(&address)?;
            of.map_or(name == library, |g| from == g.repo || g.out.iter().any(|r| r.package_repo.as_deref() == Some(from))).then(|| Had { number: number.to_owned(), name, address: address.clone() })
        });
        had.min_by_key(|h| Number::parse(&h.number))
    }

    /// The packages of libraries that are not here, which only their update tickets still ask about.
    pub(super) async fn gone_packages(&self, repo: &Path, commit: &str) -> Vec<String> {
        released_at(repo, commit).await.into_iter().map(|d| d.0).filter(|n| self.product(n).is_none()).collect()
    }

    /// Where `commit` has `library`, `vendor/` or `node_modules/`, and the repository and tree of
    /// the version it has there.
    pub(super) async fn place(&self, repo: &Path, commit: &str, library: &str) -> (String, PathBuf, String) {
        if let Some(had) = self.package_in(repo, commit, library).await
            && let (Some(tree), Some(l)) = (self.given(library).and_then(|g| g.release(&had.number)?.package_tree.clone()), self.product(library))
        {
            return (format!("node_modules/{}", had.name), l.repo.clone(), tree);
        }
        let at = self.places(repo, commit, library).await.swap_remove(0);
        (at.clone(), repo.to_owned(), format!("{commit}:{at}"))
    }

    /// The libraries `commit` has as packages.
    pub(super) async fn packages_in(&self, repo: &Path, commit: &str) -> Vec<String> {
        let mut found = vec![];
        for p in self.products.iter().filter(|p| p.given.is_some()) {
            if self.package_in(repo, commit, &p.slug).await.is_some() {
                found.push(p.slug.clone());
            }
        }
        found
    }

    /// The number that the copy in `commit` is to move to. None when it holds no copy, or the copy
    /// stays one: the library is not being published, or what is published is older than the copy.
    /// mandalia's own copies stay too: they are in more places than `vendor/`.
    pub(super) async fn moves_to(&self, repo: &Path, commit: &str, library: &str) -> Result<Option<&Release>> {
        let Some(given) = self.given(library).filter(|g| g.on) else { return Ok(None) };
        let named = manifest_at(repo, commit).await.is_some_and(|m| m.libraries.iter().any(|l| self.known_as(l) == library));
        if !named || self.places(repo, commit, library).await.len() != 1 || self.package_in(repo, commit, library).await.is_some() {
            return Ok(None);
        }
        let copy = self.copy_in(repo, commit, library, "").await?;
        let newer = copy == self.newest(library).await? || copy.as_ref().is_some_and(|c| given.coming.contains(c));
        Ok(given.out.first().filter(|out| copy == out.package_tree || !newer))
    }

    /// How `commit` has a library: the number of its package, else the tree of its copy.
    pub(super) async fn holds(&self, repo: &Path, commit: &str, library: &str, want: &str) -> Result<Option<String>> {
        match self.package_in(repo, commit, library).await {
            Some(had) => Ok(Some(had.number)),
            None => self.copy_in(repo, commit, library, want).await,
        }
    }

    /// What a product with main at `commit` is to have: the newest published number, for a package
    /// and for a copy that is to move to one, else the tree the library shares.
    pub(super) async fn target(&self, repo: &Path, commit: &str, library: &str) -> Result<Option<String>> {
        let has = self.package_in(repo, commit, library).await.is_some();
        let to = if has { self.given(library).and_then(|g| g.out.first()) } else { self.moves_to(repo, commit, library).await? };
        if has || to.is_some() { Ok(to.map(|r| r.name.clone())) } else { self.newest(library).await }
    }

    /// A commit on `main` with the package at its newest number: in every package.json and its lock
    /// file the address, and in the lock file also the number and checksum. Nothing else changes.
    pub(super) async fn raise(&self, repo: &Path, main: &str, library: &str, message: &str) -> Result<Option<String>> {
        let (Some(given), Some(had)) = (self.given(library), self.package_in(repo, main, library).await) else { return Ok(None) };
        let new = given.out.first().context("nothing is published")?;
        if Number::parse(&had.number) >= Number::parse(&new.name) {
            return Ok(None);
        }
        let sum = new.package_sha256.as_deref().context("its checksum is not known")?;
        let bytes: Vec<u8> = (0..sum.len() / 2).filter_map(|i| u8::from_str_radix(sum.get(2 * i..2 * i + 2)?, 16).ok()).collect();
        let (address, integrity) = (given.address(&had.name, new), format!("sha256-{}", STANDARD.encode(bytes)));
        let mut files = vec![];
        for line in must(repo, &["ls-tree", "-r", main]).await?.lines() {
            let Some((entry, file)) = line.split_once('\t') else { continue };
            if !matches!(file.rsplit('/').next(), Some("package.json" | "package-lock.json")) || file.split('/').any(|d| d == "node_modules" || d == "vendor") {
                continue;
            }
            let text = git(repo, &["show", &format!("{main}:{file}")]).await?.stdout;
            if text.contains(&had.address) {
                let mode = entry.split(' ').next().unwrap_or("100644").to_owned();
                files.push((mode, file.to_owned(), raised(&text, &had.address, &address, &new.name, &integrity)));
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
    /// its copy moves to, or that of a library it does not have yet. None: it is had as a copy.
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
    /// The tree of its copy, where it has one.
    pub tree: Option<String>,
}

impl Shelf {
    /// By the version that runs, and by main where that does not have the library: merged is not
    /// running. None when neither has it.
    pub(super) async fn shown(&self, p: &Known, library: &str) -> Result<Option<Shown>> {
        for commit in p.released.iter().chain(&p.main) {
            if let Some(had) = self.package_in(&p.repo, commit, library).await {
                let behind = self.given(library).map_or(0, |g| g.behind(&had.number));
                let copy = if behind == 0 { CopyState::Newest } else { CopyState::Older };
                return Ok(Some(Shown { copy, version: Some(had.number), numbered: Some(Numbered { behind, why: None, ticket: None }), tree: None }));
            }
            if self.used(&p.repo, commit).await.contains(library) {
                let tree = self.copy_in(&p.repo, commit, library, &self.newest(library).await?.unwrap_or_default()).await?;
                let copy = self.compare(self.find(library).await.as_ref(), tree.as_deref()).await?;
                return Ok(Some(Shown { copy, version: self.number_of(library, tree.as_deref()).await?, numbered: None, tree }));
            }
        }
        Ok(None)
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
