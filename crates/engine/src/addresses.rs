//! A product's address and what goes with a rename. Nothing stored moves (`Product::home`), so work
//! that is going on goes on. Only the person's folder follows the new name, when that loses nothing.
use crate::Engine;
use crate::git::{self, git, must};
use anyhow::Result;
use serde::Serialize;
use std::net::IpAddr;
use std::path::Path;
use std::sync::Arc;
use store::Product;
use tokio::fs;

/// The one address at which the person's own devices reach mandalia over Tailscale.
#[derive(Clone)]
pub struct Phone {
    /// `<machine>.<tailnet>.ts.net`
    pub host: String,
    /// Whose requests count, as `Tailscale-User-Login` names them.
    pub login: String,
    /// The Tailscale container's own address: only from there is that name believed.
    pub from: IpAddr,
}

/// A product's port there is this and its `id`, so that a rename never moves it.
pub const FIRST_PORT: i64 = 10_000;

/// What a new name would change, for the person to read before they say yes.
#[derive(Debug, Serialize)]
pub struct Renaming {
    /// The short name it would have.
    pub address: String,
    /// The one that would fit the name, when another product has or had it.
    pub taken: Option<String>,
    /// Whether it keeps something in the browser, which stays with the old address.
    pub browser: bool,
    /// The person's folder, and whether it can be renamed now.
    pub folder: Option<(String, bool)>,
    /// What its repository on GitHub would be called, when that follows the name.
    pub repository: Option<String>,
}

/// Whether nothing in the person's folder is changed or open, as far as that can be seen.
async fn untouched(dir: &Path) -> Result<bool> {
    if !dir.join(".git").exists() || dir.join(".git/index.lock").exists() {
        return Ok(false);
    }
    if !must(dir, &["status", "--porcelain"]).await?.is_empty() || must(dir, &["rev-parse", "--abbrev-ref", "HEAD"]).await? != "main" {
        return Ok(false);
    }
    // What editors and office programs leave beside a file while it is open, ignored or not.
    let held = |f: &str| f.ends_with(".swp") || f.ends_with(".swo") || ["~$", ".~lock.", ".#"].iter().any(|s| f.starts_with(s));
    Ok(!must(dir, &["ls-files", "--others"]).await?.lines().any(|l| held(l.rsplit('/').next().unwrap_or(l))))
}

/// Whether the built pages in `dir` write to the browser's own storage.
async fn writes_to_browser(dir: std::path::PathBuf) -> bool {
    let mut next = vec![dir];
    while let Some(dir) = next.pop() {
        let Ok(mut all) = fs::read_dir(&dir).await else { continue };
        while let Ok(Some(f)) = all.next_entry().await {
            let path = f.path();
            if f.file_type().await.is_ok_and(|t| t.is_dir()) {
                next.push(path);
            } else if path.extension().is_some_and(|x| x == "js" || x == "mjs" || x == "html")
                && let Ok(text) = fs::read_to_string(&path).await
                && ["localStorage", "indexedDB", "document.cookie"].iter().any(|w| text.contains(w))
            {
                return true;
            }
        }
    }
    false
}

impl Engine {
    pub fn phone(&self) -> Option<Phone> {
        crate::locked(&self.phone).clone()
    }

    /// None is the usual case: mandalia answers on this computer only.
    pub fn set_phone(&self, phone: Option<Phone>) {
        *crate::locked(&self.phone) = phone.map(|p| Phone { host: p.host.to_lowercase(), ..p });
    }

    /// Where a link to the product leads, from a page opened at the phone's `host` or on this computer.
    pub fn address_of(&self, p: &Product, phone: Option<&str>) -> String {
        match phone {
            None => format!("http://{}.localhost:{}", p.slug, self.config.port),
            Some(host) if self.own_address(p.id).is_some() => format!("https://{host}"),
            Some(host) => format!("https://{host}:{}", FIRST_PORT + p.id),
        }
    }

    /// Where a request for `at` under the name `asked` goes on to, when that is an old one. Not
    /// for good in the browser's memory: the product may be given that name back.
    pub fn moved_to(&self, p: &Product, asked: &str, at: &str) -> Option<String> {
        (asked != p.slug).then(|| self.address_of(p, None) + at)
    }

    pub async fn rename(self: &Arc<Self>, product: i64, name: &str, seen: Option<&str>) -> Result<()> {
        self.store.rename_product(product, name, seen).await?;
        // A turn can be held for minutes, so the folder follows beside the answer.
        let e = self.clone();
        tokio::spawn(async move { e.phase("the folder of a renamed product", e.settle_folder(product)).await });
        Ok(())
    }

    /// The person's folder. One whose move was cut off before it was written down is found.
    pub(crate) async fn folder(&self, p: &Product) -> std::path::PathBuf {
        let now = self.store.product_by_id(p.id).await;
        let p = now.as_ref().unwrap_or(p);
        let kept = self.config.products.join(p.folder.as_ref().unwrap_or(&p.slug));
        if p.folder_due && !kept.exists() { self.config.products.join(&p.slug) } else { kept }
    }

    /// Renames the person's folder like the product, or leaves it for good under the name it has.
    pub(crate) async fn settle_folder(&self, product: i64) -> Result<()> {
        let _turn = self.turn(product).await;
        let p = self.store.product_by_id(product).await?;
        let (Some(old), true) = (&p.folder, p.folder_due) else { return Ok(()) };
        let (from, to) = (self.config.products.join(old), self.config.products.join(&p.slug));
        let moved = !from.exists() || from == to || (!to.exists() && untouched(&from).await? && fs::rename(&from, &to).await.is_ok());
        self.store.folder_settled(p.id, (!moved).then_some(old)).await?;
        self.tell("state", Some(p.id), None);
        Ok(())
    }

    pub async fn rename_preview(&self, p: &Product, name: &str) -> Result<Renaming> {
        let (address, taken) = match self.store.new_address(p, name).await? {
            Some((new, true)) => (new, None),
            other => (p.slug.clone(), other.map(|w| w.0)),
        };
        let mut browser = false;
        if let Some(commit) = &p.released_commit
            && self.own_address(p.id).is_none()
            && let repo = self.repo(p.home())
            && let Some(tree) = git::rev(&repo, &format!("{commit}^{{tree}}")).await?
        {
            // A server sets cookies itself; the pages' own storage shows in what was built.
            let sets = git(&repo, &["grep", "-qiI", "set-cookie", commit, "--", ".", ":!*.md", ":!*lock*", ":!tests", ":!vendor"]).await?.ok;
            let pages = self.manifest(p, commit).await?.run.pages;
            browser = sets || writes_to_browser(self.tree_dir(&tree).join(pages)).await;
        }
        let dir = self.folder(p).await;
        let folder = match dir.file_name().filter(|_| dir.exists()) {
            Some(n) => Some((n.to_string_lossy().into_owned(), !self.config.products.join(&address).exists() && untouched(&dir).await?)),
            None => None,
        };
        let repository = crate::github::new_name(&self.store.mirror(p.id).await?, name, p.home());
        Ok(Renaming { address, taken, browser, folder, repository })
    }
}
