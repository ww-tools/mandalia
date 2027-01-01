//! A library given out as a package: a product that shares a folder with a package.json. Each finished
//! change of it gets a number, and after the person's yes each number's file goes into a release of
//! the library's public repository. A number never gets other content.
use super::copies::{Found, Helpers};
use crate::git::{self, must};
use crate::products::is_own_way;
use crate::run::Out;
use crate::steps::{STEP_GB, own, path};
use crate::{Engine, locked, manifest};
use anyhow::{Context, Result, ensure};
use domain::StepKind;
use domain::libraries::{Libraries, Package, PackageFind, UsedPackage};
use domain::versions::Number;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use store::Product;
use tokio::fs;

/// Where a release's files are fetched from. GitHub sends the download on to another of its names.
pub(crate) const PACKAGE_HOSTS: [&str; 3] = ["github.com", "objects.githubusercontent.com", "release-assets.githubusercontent.com"];
/// Where the newest releases of the repositories that products have packages from are kept.
const NEWEST: &str = "package_newest";

#[derive(Default)]
pub(crate) struct Packages {
    /// Held while versions are being published.
    sending: Arc<tokio::sync::Mutex<()>>,
    /// When a product's publishing last failed or was held back, and at which commit.
    stopped: Mutex<HashMap<i64, (String, Instant)>>,
    /// The attempts whose installing may fetch published packages.
    pub(crate) fetching: Mutex<HashSet<i64>>,
    looked: Mutex<Option<Instant>>,
}

/// What publishing needs from outside: containers, or a test's stand-ins.
pub(crate) trait Shop {
    /// The file of this version, made from `commit` unless it was made before, and what was found in
    /// it that must not become public.
    async fn pack(&self, commit: &str, library: &Shared, version: &str) -> Result<(PathBuf, Vec<Found>)>;
    /// Runs `publish.mjs` with the job, filled in with where things are.
    async fn send(&self, job: Value, files: &Path) -> Result<Out>;
}

/// The folder a library shares, and its package's name.
pub(crate) struct Shared {
    folder: String,
    pub(crate) name: String,
}

async fn text_at(repo: &Path, commit: &str, file: &str) -> Option<String> {
    must(repo, &["show", &format!("{commit}:{file}")]).await.ok()
}

/// What `commit` gives out as a package: its shared folder, when that has a package.json.
pub(crate) async fn shared(repo: &Path, commit: &str) -> Option<Shared> {
    let manifest: serde_json::Value = serde_json::from_str(&text_at(repo, commit, "mandalia.json").await?).ok()?;
    let folder = manifest.get("shares")?.as_str().filter(|f| domain::libraries::is_folder(f))?.to_owned();
    let package: serde_json::Value = serde_json::from_str(&text_at(repo, commit, &format!("{folder}/package.json")).await?).ok()?;
    let name = package.get("name")?.as_str()?.to_owned();
    let plain = name.len() <= 100 && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "@/-._".contains(c));
    plain.then_some(Shared { folder, name })
}

/// The name npm gives the packed file.
pub(crate) fn file_of(name: &str, version: &str) -> String {
    format!("{}-{version}.tgz", name.trim_start_matches('@').replace('/', "-"))
}

/// The repository and number in the address of a release's packed file, as mandalia publishes it.
pub(crate) fn release_of(address: &str) -> Option<(&str, &str)> {
    let (repo, rest) = address.strip_prefix("https://github.com/")?.split_once("/releases/download/v")?;
    let (version, file) = rest.split_once('/')?;
    (repo.split('/').count() == 2 && repo.chars().all(|c| c.is_ascii_alphanumeric() || "/-._".contains(c)) && Number::parse(version).is_some() && file.ends_with(&format!("-{version}.tgz")))
        .then_some((repo, version))
}

/// The address of the packed file in a release of `repo`.
pub(crate) fn address_of(repo: &str, package: &str, number: &str) -> String {
    format!("https://github.com/{repo}/releases/download/v{number}/{}", file_of(package, number))
}

/// The latest release GitHub named for a library's repository: its number, and the `sha256` of each
/// packed file in it.
#[derive(serde::Deserialize)]
pub(crate) struct Newest {
    pub number: String,
    pub files: BTreeMap<String, String>,
}

/// The dependencies of one package.json that are such files: name and address.
fn released_in(package_json: &str) -> BTreeSet<(String, String)> {
    let package: Value = serde_json::from_str(package_json).unwrap_or_default();
    let kinds = ["dependencies", "devDependencies", "optionalDependencies"].iter().filter_map(|k| package.get(k)?.as_object());
    kinds.flatten().filter_map(|(name, at)| Some((name.clone(), at.as_str().filter(|a| release_of(a).is_some())?.to_owned()))).collect()
}

/// Those of every package.json of a product's own at `commit`.
pub(crate) async fn released_at(repo: &Path, commit: &str) -> BTreeSet<(String, String)> {
    let listed = must(repo, &["ls-tree", "-r", "--name-only", commit]).await.unwrap_or_default();
    let mut found = BTreeSet::new();
    for file in listed.lines().filter(|f| f.rsplit('/').next() == Some("package.json") && !f.split('/').any(|d| d == "node_modules" || d == "vendor")) {
        found.extend(released_in(&text_at(repo, commit, file).await.unwrap_or_default()));
    }
    found
}

/// The finds as the page lists them: places of one kind in one file are one line, as nothing else
/// tells them apart.
fn listed(found: Vec<Found>) -> Vec<PackageFind> {
    let mut all: Vec<PackageFind> = vec![];
    for f in found {
        if all.iter().any(|a| a.ids.contains(&f.id)) {
            continue;
        }
        match all.iter_mut().find(|a| a.kind == f.kind && a.file == f.file) {
            Some(a) => a.ids.push(f.id),
            None => all.push(PackageFind { kind: f.kind, file: f.file, ids: vec![f.id] }),
        }
    }
    all
}

/// Publishes what waits of a library, the oldest first: an upload that stopped, then the newest
/// number. Returns why something was not sent, when that is for the person to know, and the finds that
/// the person can say are fine. `to` says where
/// the releases go: the product's repository, or with `alone` the package's. The newest number that
/// was sent to the other of the two waits again, so a change of way is carried out at once.
async fn publish(shop: &impl Shop, engine: &Engine, p: &Product, mut to: Value, allowed: &[String], main: &str) -> Result<(Option<String>, Vec<Found>)> {
    let (repo, releases) = (engine.repo(p.home()), engine.store.numbered(p.id).await?);
    let (mut waiting, mut versions, mut said, mut name) = (vec![], vec![], None, String::new());
    let mut held: Vec<Found> = vec![];
    for (i, r) in releases.iter().filter(|r| r.package_tree.is_some()).enumerate().collect::<Vec<_>>().into_iter().rev() {
        // Sent counts only where numbers now go, for the newest: after a change of way it is sent there too.
        let there = r.package_sent_at.is_some() && (i > 0 || r.package_also || r.package_repo.is_some() != to["alone"].is_null());
        let (Some(commit), false) = (&r.commit_hash, there) else { continue };
        // Only what GitHub already has the files of.
        if (i > 0 && r.package_sha256.is_none()) || !git::is_ancestor(&repo, commit, main).await? {
            continue;
        }
        let library = shared(&repo, commit).await.context("it has no package.json")?;
        let (file, found) = shop.pack(commit, &library, &r.name).await?;
        let sha: String = Sha256::digest(fs::read(&file).await?).iter().map(|b| format!("{b:02x}")).collect();
        let found: Vec<Found> = found.into_iter().filter(|f| !allowed.contains(&f.id)).collect();
        if let Some(f) = found.first() {
            said = Some(format!("The packed file of {} has {} in {}, so it was not published.", r.name, f.kind, f.file.as_deref().unwrap_or_default()));
            held.extend(found);
        } else if r.package_sha256.as_ref().is_some_and(|before| *before != sha) {
            said = Some(format!("{} would get other content than it was given before, so it was not published.", r.name));
        } else {
            engine.store.package(r.id, None, Some(&sha), false, None).await?;
            versions.push(json!({ "number": r.name, "commit": commit, "file": file, "sha256": sha }));
            waiting.push(r);
            name = library.name;
        }
    }
    if waiting.is_empty() {
        return Ok((said, held));
    }
    (to["main"], to["name"], to["allowed"], to["versions"]) = (json!(main), json!(name), json!(allowed), json!(versions));
    let (o, mut alone) = (shop.send(to, &engine.config.data.join("packages").join(p.home())).await?, None);
    *locked(&engine.github.asked_public) = None;
    for line in o.stdout.lines() {
        if let Some((id, repo)) = line.strip_prefix("made ").and_then(|l| l.split_once(' ')) {
            engine.store.made_package(p.id, id.parse()?, repo).await?;
            alone = Some(repo);
        }
        if let Some(r) = line.strip_prefix("sent ").and_then(|number| waiting.iter().find(|r| r.name == number)) {
            engine.store.package(r.id, None, None, true, alone).await?;
        }
        said = line.strip_prefix("said ").map(str::to_owned).or(said);
        if let Some(found) = line.strip_prefix("found ") {
            held.extend(serde_json::from_str::<Vec<Found>>(found)?);
        }
    }
    ensure!(o.ok, "{}", super::said(&o.stderr));
    Ok((said, held))
}

impl Shop for Helpers {
    async fn pack(&self, commit: &str, library: &Shared, version: &str) -> Result<(PathBuf, Vec<Found>)> {
        let (e, slug) = (&self.engine, self.product.home());
        let (at, called) = (format!("packages/{slug}"), format!("{}-pack-{slug}", e.config.name));
        let dir = e.config.data.join(&at);
        let name = file_of(&library.name, version);
        let file = dir.join(version).join(&name);
        let manifest = e.manifest(&self.product, commit).await?;
        let image = e.made(&manifest.tools, None).await?;
        // As the helpers that send copies, with the product's tools and no more than a step may use.
        let run = async |network: &str, mounts: &[(&str, &str)], command: &[&str]| {
            let mut more = vec!["--memory".to_owned(), format!("{STEP_GB}g"), "--cpus".into(), "2".into(), "-e".into(), "npm_config_cache=/cache/npm".into()];
            more.extend(["--mount".into(), format!("type=volume,src={},dst=/cache", e.volume("cache"))]);
            more.extend(mounts.iter().flat_map(|(from, to)| ["--mount".into(), format!("type=volume,src={},dst={to},volume-subpath={at}/{from}", e.volume("data"))]));
            let proxy = format!("HTTPS_PROXY=http://relay:{}", crate::relay::PORT);
            let env: &[&str] = if network == "none" { &["HOME=/tmp"] } else { &["HOME=/tmp", "CI=1", &proxy] };
            let mut args = self.args(network, env, &more, command);
            args.iter_mut().filter(|a| **a == e.config.step_image).for_each(|a| a.clone_from(&image));
            let o = self.run(args).await?;
            ensure!(o.ok, "{}", crate::run::tail(&o.stderr, 300));
            anyhow::Ok(o.stdout)
        };
        if !fs::try_exists(&file).await? {
            let (work, out) = (dir.join("work"), dir.join("out"));
            for d in [&work, &out] {
                let _ = fs::remove_dir_all(d).await;
                fs::create_dir_all(d).await?;
            }
            must(&e.config.data, &["clone", "-q", "--no-hardlinks", "--no-checkout", path(&e.repo(slug))?, path(&work)?]).await?;
            must(&work, &["checkout", "-q", "--detach", commit]).await?;
            own(&dir).await?;
            let mounts = [("work", "/workspace"), ("out", "/out")];
            // Its packages first, through the relay, then the packing with no network.
            let relay = format!("{}-relay", e.config.name);
            e.docker.network(&called, true, &[(&relay, "relay")]).await?;
            let installed = run(&called, &mounts, &["sh", "-c", &format!("cd /workspace && {}", manifest.install)]).await;
            e.docker.drop_network(&called, &[&relay]).await;
            installed?;
            run("none", &mounts, &["node", "/opt/mandalia/pack.mjs", "pack", "/workspace", "/out", &library.folder, version, &name]).await?;
            // The product's own code wrote it: a link would lead elsewhere.
            ensure!(fs::symlink_metadata(out.join(&name)).await?.is_file(), "packing made no file");
            fs::create_dir_all(dir.join(version)).await?;
            fs::rename(out.join(&name), &file).await?;
        }
        // Read by itself, where nothing of the product's runs.
        let found = run("none", &[(version, "/packed")], &["node", "/opt/mandalia/pack.mjs", "look", &format!("/packed/{name}"), &library.folder, &library.name, version]).await?;
        Ok((file, serde_json::from_str(&found)?))
    }

    async fn send(&self, mut job: Value, files: &Path) -> Result<Out> {
        job["repo"] = json!("/repo");
        job["gh"] = if self.gh.scripted { json!(["node", "/opt/mandalia/scripted-gh.mjs"]) } else { json!(["/gh/bin/gh"]) };
        job["github"] = json!(if self.gh.scripted { "/gh/github/" } else { "https://github.com/" });
        // The files are where the job says, only to be read.
        let inside = files.strip_prefix(&self.engine.config.data).ok().context("the files are elsewhere")?;
        let data = format!("type=volume,src={},dst={},volume-subpath={},readonly", self.engine.volume("data"), path(files)?, path(inside)?);
        let mounts = ["--mount".to_owned(), format!("type=volume,src={},dst=/gh", self.gh.volume), "--mount".to_owned(), data];
        let env = ["HOME=/tmp", "GH_CONFIG_DIR=/gh/config", "GH_PROMPT_DISABLED=1", "GIT_TERMINAL_PROMPT=0"];
        self.run(self.args("bridge", &env, &mounts, &["node", "/opt/mandalia/publish.mjs", &job.to_string()])).await
    }
}

impl Engine {
    /// A version that was just finished is the package's too, so the middle number goes up with it.
    /// Any other change of the shared folder that runs raises the last number, in a row that only
    /// the package has: planning never sees it, so what the person planned goes on as it was.
    pub(crate) async fn number_package(&self, p: &Product) -> Result<()> {
        let repo = self.repo(p.home());
        let Some(released) = &p.released_commit else { return Ok(()) };
        if shared(&repo, released).await.is_none() || is_own_way(&repo).await? || self.store.running().await?.iter().any(|a| a.product_id == p.id && a.kind == StepKind::Version) {
            return Ok(());
        }
        let folder_of = async |commit: &str| git::rev(&repo, &format!("{commit}:{}", shared(&repo, commit).await?.folder)).await.ok().flatten();
        let releases = self.store.numbered(p.id).await?;
        let top = releases.iter().find(|r| r.released_at.is_some() && Number::parse(&r.name).is_some());
        if let Some(top) = top.filter(|r| r.package_tree.is_none())
            && let Some(commit) = &top.commit_hash
            && let Some(tree) = folder_of(commit).await
        {
            return self.store.package(top.id, Some(&tree), None, false, None).await;
        }
        let last = releases.iter().find_map(|r| Some((r.package_tree.as_ref()?, r.commit_hash.as_ref()?)));
        // Only what differs from the last number's.
        let Some(tree) = folder_of(released).await.filter(|t| last.is_none_or(|l| l.0 != t)) else { return Ok(()) };
        let mut number = top.and_then(|r| Number::parse(&r.name)).map_or(Number(0, 0, 1), |n| Number(n.0, n.1, n.2 + 1));
        // Passed over: the number of a version the person planned, and one with a tag someone else made.
        while releases.iter().any(|r| Number::parse(&r.name) == Some(number)) || git::rev(&repo, &format!("refs/tags/v{number}^{{commit}}")).await?.is_some_and(|there| there != *released) {
            number.2 += 1;
        }
        let notes = must(&repo, &["log", "--no-merges", "--max-count=20", "--format=%s", &last.map_or_else(|| released.clone(), |l| format!("{}..{released}", l.1)), "--"]).await?;
        if self.store.number_package(p.id, number, &tree, released, &notes).await? {
            must(&repo, &["update-ref", &format!("refs/tags/v{number}"), released]).await?;
            self.github.look_again(p.id);
            self.tell("state", Some(p.id), None);
        }
        Ok(())
    }

    /// Publishes one library's waiting versions, when the person said yes to it.
    async fn publish_library(&self, shop: &impl Shop, p: &Product) -> Result<()> {
        let (mirror, (on, _, alone, package, _)) = (self.store.mirror(p.id).await?, self.store.publishing(p.id).await?);
        // Only the package: nothing of the history leaves, so the copy need not be up to date.
        let (main, id) = if alone { (p.main_commit.as_ref(), package) } else { (mirror.sent.as_ref(), mirror.id) };
        let (true, true, Some(main), true) = (mirror.on, on, main, alone || id.is_some()) else { return Ok(()) };
        let record = self.record().await?.unwrap_or_default();
        let to = json!({ "id": id, "alone": alone.then(|| json!({ "place": record.place, "account": record.account })) });
        let (note, found) = publish(shop, self, p, to, &mirror.allowed, main).await.unwrap_or_else(|why| {
            eprintln!("packages: {}: {}", p.name, super::clean(&format!("{why:#}")));
            (Some("Publishing did not work this time. mandalia tries again.".to_owned()), vec![])
        });
        // The person said that something is fine while this ran: what it found is old. Again at once.
        if self.store.mirror(p.id).await?.allowed.0 != mirror.allowed.0 {
            return Ok(());
        }
        let problem = format!("package-{}", p.home());
        if let Some(why) = &note {
            locked(&self.packages.stopped).insert(p.id, (main.clone(), Instant::now()));
            self.store.problem(&problem, &format!("{}: {why}", p.name), "Its page says more, under How it runs.").await?;
        } else {
            self.store.solved(&problem).await?;
        }
        self.store.set_publishing(p.id, None, None, note.as_deref()).await?;
        self.store.keep_package_finds(p.id, &listed(found)).await?;
        self.tell("state", Some(p.id), None);
        Ok(())
    }

    /// Publishes, and asks for newer numbers, beside the loop.
    pub(crate) fn tend_packages(self: &Arc<Self>) {
        let Ok(one) = self.packages.sending.clone().try_lock_owned() else { return };
        let e = self.clone();
        tokio::spawn(async move {
            let _one = one;
            // Ten minutes after a stop, unless the library moved meanwhile.
            let waits = |p: &Product| locked(&e.packages.stopped).get(&p.id).is_some_and(|(at, when)| p.main_commit.as_ref() == Some(at) && when.elapsed() < Duration::from_secs(600));
            for p in e.store.publishers().await.unwrap_or_default().into_iter().filter(|p| e.github.connected() && !waits(p)) {
                e.phase(&format!("publishing {}", p.name), e.publish_library(&Helpers { engine: e.clone(), gh: e.gh(), product: p.clone() }, &p)).await;
            }
            e.phase("newest libraries", e.look_for_newest()).await;
        });
    }

    /// The person's switch on a library's page. A yes says whether only the package becomes public.
    pub async fn publish_package_switch(&self, product: i64, on: bool, alone: bool) -> Result<()> {
        self.store.set_publishing(product, Some(on), on.then_some(alone), None).await?;
        self.store.keep_package_finds(product, &[]).await?;
        locked(&self.packages.stopped).remove(&product);
        self.store.solved(&format!("package-{}", self.store.product_by_id(product).await?.home())).await?;
        self.nudge();
        Ok(())
    }

    /// The person's "That is fine" on a library's page. Publishing goes on at once.
    pub async fn allow_package_finds(&self, product: i64, ids: &[String]) -> Result<()> {
        self.store.allow_package_finds(product, ids).await?;
        locked(&self.packages.stopped).remove(&product);
        self.nudge();
        Ok(())
    }

    /// Whether this attempt may reach where published packages are: asked for while installing, or a
    /// step that `reads` in a product that uses one.
    pub(crate) async fn fetches_packages(&self, attempt: i64, product: i64, reads: bool) -> Result<bool> {
        let p = self.store.product_by_id(product).await?;
        Ok(locked(&self.packages.fetching).contains(&attempt) || reads && p.main_commit.is_some() && self.uses_package(&p, "main").await?)
    }

    /// Whether `commit` uses a published package: of a library published here, or one that new
    /// products or the product's own main already have. A builder cannot open GitHub by naming any.
    async fn uses_package(&self, p: &Product, commit: &str) -> Result<bool> {
        let (repo, published) = (self.repo(p.home()), self.store.published().await?);
        let named = text_at(&repo, commit, "mandalia.json").await.and_then(|t| manifest::read(&t).ok()).is_some_and(|m| published.iter().any(|(slug, _)| m.libraries.contains(slug)));
        let mut known = released_at(&repo, "main").await;
        known.extend(released_in(&fs::read_to_string(self.config.template.join("package.json")).await.unwrap_or_default()));
        let mut known: HashSet<&str> = known.iter().filter_map(|d| release_of(&d.1)).map(|r| r.0).chain(published.iter().map(|p| p.1.as_str())).collect();
        // A library that changed the way it is published has numbers in both of its repositories.
        let repos = self.store.package_repos().await?;
        let theirs: HashSet<i64> = repos.iter().filter(|r| known.contains(r.1.as_str())).map(|r| r.0).collect();
        known.extend(repos.iter().filter(|r| theirs.contains(&r.0)).map(|r| r.1.as_str()));
        Ok(named || released_at(&repo, commit).await.iter().filter_map(|d| release_of(&d.1)).any(|r| known.contains(r.0)))
    }

    /// Lets this attempt's installing fetch, until its step is tidied away.
    pub(crate) async fn let_fetch(&self, attempt: i64, p: &Product, commit: &str) -> Result<()> {
        let uses = self.uses_package(p, commit).await?.then_some(attempt);
        locked(&self.packages.fetching).extend(uses);
        Ok(())
    }

    /// Asks GitHub once an hour for the newest release of each repository a package comes from.
    async fn look_for_newest(&self) -> Result<()> {
        if locked(&self.packages.looked).is_some_and(|t| t.elapsed() < Duration::from_secs(3600)) {
            return Ok(());
        }
        *locked(&self.packages.looked) = Some(Instant::now());
        let mut repos = HashSet::new();
        for c in self.store.products().await?.into_iter().filter(|c| c.product.main_commit.is_some()) {
            repos.extend(released_at(&self.repo(c.product.home()), "main").await.iter().filter_map(|d| release_of(&d.1)).map(|r| r.0.to_owned()));
        }
        if repos.is_empty() {
            return Ok(());
        }
        let before = self.store.kept(NEWEST).await?.unwrap_or_else(|| json!({})).to_string();
        let label = format!("mandalia.name={}", self.config.name);
        let mut args = vec!["run", "--rm", "--label", &label, "--network", "bridge", "--user", "1000:1000", "--cap-drop", "ALL"];
        args.extend(crate::docker::HELPER.into_iter().chain([self.config.step_image.as_str(), "node", "/opt/mandalia/publish.mjs", "newest", &before]).chain(repos.iter().map(String::as_str)));
        let said = self.docker.call(&args, Duration::from_secs(120)).await?;
        ensure!(said.ok, "{}", crate::run::tail(&said.stderr, 300));
        self.store.keep(NEWEST, Some(&serde_json::from_str(&said.stdout)?)).await
    }

    pub(crate) async fn newest_outside(&self) -> Result<BTreeMap<String, Newest>> {
        let kept: BTreeMap<String, Value> = self.store.kept(NEWEST).await?.and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default();
        Ok(kept.into_iter().filter_map(|(repo, v)| Some((repo, serde_json::from_value(v).ok()?))).collect())
    }

    /// What a product's page says about packages.
    pub(crate) async fn add_packages(&self, slug: &str, page: &mut Libraries) -> Result<()> {
        let all = self.store.products().await?;
        let Some(p) = all.iter().map(|c| &c.product).find(|p| p.home() == slug) else { return Ok(()) };
        let repo = self.repo(slug);
        if let Some(released) = &p.released_commit
            && shared(&repo, released).await.is_some()
        {
            let releases = self.store.numbered(p.id).await?;
            let (publish, note, only, _, repo) = self.store.publishing(p.id).await?;
            let newest = releases.iter().find(|r| r.package_tree.is_some()).map(|r| r.name.clone());
            let published = releases.iter().find(|r| r.package_sent_at.is_some()).map(|r| r.name.clone());
            let sent = |alone: bool| releases.iter().any(|r| r.package_sent_at.is_some() && (r.package_also || r.package_repo.is_some() == alone));
            // Where numbers now go once one is there, until then where the published ones are.
            let at = if sent(only) == only { repo.map(|r| format!("https://github.com/{r}")) } else { p.github_url.clone() };
            let url = at.filter(|_| published.is_some()).map(|u| format!("{u}/releases"));
            let found = self.store.package_finds(p.id).await?;
            page.package = Some(Package { publish, only, open: sent(false), url, newest, published, note, found });
        }
        let cached = self.newest_outside().await?;
        let repos = self.store.package_repos().await?;
        // By the version that runs, and main only where that does not have the package.
        let mut used = match &p.released_commit {
            Some(released) => released_at(&repo, released).await,
            None => BTreeSet::new(),
        };
        let running: HashSet<String> = used.iter().map(|d| d.0.clone()).collect();
        used.extend(released_at(&repo, "main").await.into_iter().filter(|d| !running.contains(&d.0)));
        for (name, address) in used {
            let Some((of, version)) = release_of(&address) else { continue };
            // A library published from here is listed with the others, by what runs.
            if repos.iter().any(|r| r.1 == of && all.iter().any(|c| c.product.id == r.0 && c.product.home() != slug)) {
                continue;
            }
            page.packages.push(UsedPackage {
                name,
                version: version.to_owned(),
                newest: cached.get(of).map(|n| n.number.clone()),
                why: None,
                ticket: None,
                url: format!("https://github.com/{of}/releases"),
            });
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "packages_tests.rs"]
mod tests;
