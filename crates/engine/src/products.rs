//! Products: their repository, the person's folder, and keeping them running.
use crate::git::{self, must};
use crate::manifest::{self, PORT};
use crate::steps::{Done, path};
use crate::{Engine, docker::Spec, locked};
use anyhow::{Context, Result};
use domain::{icon, *};
use std::{path::Path, sync::Arc, time::Duration};
use store::{Product, ProductCard};
use tokio::fs;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// How the note about a folder that does not fit begins, so that it can be told from the others.
const NO_FIT: &str = "Your own changes in this product's folder do not fit";

/// What became of the commits in the person's folder.
#[derive(Debug, PartialEq)]
pub(crate) enum TakenIn {
    Nothing,
    /// The repository's main is now the folder's.
    Took(String),
    /// Both had commits of their own, and main is now the two joined.
    Joined(String),
    /// Nothing moved. The files that both changed, or none when the two share no history.
    DoesNotFit(String),
}

/// The message of a commit that joins the folder's changes.
pub(crate) const FROM_FOLDER: &str = "Join in the changes made in the folder";

/// Makes the commits of the main in `dir` part of the repository's main. `dir` is only read.
pub(crate) async fn bring_in(repo: &Path, dir: &Path, joining: &str) -> Result<TakenIn> {
    let Some(theirs) = git::rev(dir, "refs/heads/main").await? else { return Ok(TakenIn::Nothing) };
    // By its id, not through FETCH_HEAD: a fetch for another ticket may write that at any moment.
    must(repo, &["fetch", "-q", path(dir)?, &theirs]).await?;
    let ours = must(repo, &["rev-parse", "main"]).await?;
    // Not "is the commit known here": it is after the first look, also when that took nothing in.
    if git::is_ancestor(repo, &theirs, &ours).await? {
        return Ok(TakenIn::Nothing);
    }
    let (new, taken) = if git::is_ancestor(repo, &ours, &theirs).await? {
        (theirs.clone(), TakenIn::Took(theirs))
    } else if !git::git(repo, &["merge-base", &ours, &theirs]).await?.ok {
        return Ok(TakenIn::DoesNotFit(String::new()));
    } else {
        match git::merge(repo, &ours, &theirs, joining).await? {
            git::Merged::Commit(joined) => (joined.clone(), TakenIn::Joined(joined)),
            git::Merged::Conflict(files) => return Ok(TakenIn::DoesNotFit(files)),
        }
    };
    must(repo, &["update-ref", "refs/heads/main", &new, &ours]).await?;
    Ok(taken)
}

/// Puts the repository's main in the person's folder. False when it does not fit there.
pub(crate) async fn bring_up_to_date(repo: &Path, dir: &Path) -> Result<bool> {
    // By its id: the person or their editor may fetch at any moment, and FETCH_HEAD stays theirs.
    let main = must(repo, &["rev-parse", "main"]).await?;
    must(dir, &["fetch", "-q", "--no-write-fetch-head", path(repo)?, &main]).await?;
    Ok(git::git(dir, &["merge", "-q", "--ff-only", &main]).await?.ok)
}

/// Whether the person's folder lacks finished work. A folder that is not there lacks nothing.
pub(crate) async fn is_behind(repo: &Path, dir: &Path) -> Result<bool> {
    if !dir.join(".git").exists() {
        return Ok(false);
    }
    let main = must(repo, &["rev-parse", "main"]).await?;
    // Asked in the folder: it does not know the id of work it never got, so that is no ancestor.
    Ok(!git::is_ancestor(dir, &main, "refs/heads/main").await?)
}

fn no_fit(files: &str) -> String {
    if files.is_empty() {
        return format!("{NO_FIT} the newest version, so neither is copied to the other. Both are kept.");
    }
    format!("{NO_FIT} the finished work: both changed the same lines in {files}. Neither is copied to the other, and both are kept. To join them, undo your change in those lines and save that.")
}

/// mandalia itself, which releases its own way: no version of it is planned, written or tagged here.
pub(crate) async fn is_own_way(repo: &Path) -> Result<bool> {
    Ok(git::git(repo, &["cat-file", "-e", "main:release/auto.mjs"]).await?.ok)
}

/// The files a new product starts with, put into the folder `work`.
pub(crate) async fn from_template(template: &Path, work: &Path, slug: &str, name: &str) -> Result<()> {
    let from = format!("{}/.", path(template)?);
    anyhow::ensure!(crate::run::run("cp", &["-r", &from, path(work)?], Duration::from_secs(60)).await?.ok, "the template could not be copied");
    for f in ["index.html", "package.json", "package-lock.json", "README.md"] {
        let at = work.join(f);
        let text = fs::read_to_string(&at).await?;
        let name = if f.ends_with(".json") { slug.to_owned() } else { name.replace('<', "").replace('&', "and") };
        fs::write(&at, text.replace("PRODUCT_NAME", &name)).await?;
    }
    fs::create_dir_all(work.join("public")).await?;
    Ok(fs::write(work.join("public/icon.svg"), icon::svg(name)).await?)
}

impl Engine {
    /// A product's picture and its type: the one its built pages name, else mandalia's drawing.
    pub async fn icon(&self, p: &Product) -> (&'static str, Vec<u8>) {
        self.own_icon(p).await.unwrap_or_else(|| ("image/svg+xml", icon::svg(&p.name).into_bytes()))
    }

    async fn own_icon(&self, p: &Product) -> Option<(&'static str, Vec<u8>)> {
        let commit = p.released_commit.as_ref().or(p.main_commit.as_ref())?;
        let tree = must(&self.repo(p.home()), &["rev-parse", &format!("{commit}^{{tree}}")]).await.ok()?;
        let pages = self.tree_dir(&tree).join(self.manifest(p, commit).await.ok()?.run.pages);
        let pages = fs::canonicalize(pages).await.ok()?;
        let named = icon::named_in(&fs::read_to_string(pages.join("index.html")).await.ok()?)?.trim_start_matches('/').to_owned();
        // A product's files may point anywhere, so only what lies among its pages is read.
        let file = fs::canonicalize(pages.join(named)).await.ok().filter(|f| f.starts_with(&pages))?;
        let kind = match file.extension()?.to_str()? {
            "svg" => "image/svg+xml",
            "png" => "image/png",
            "ico" => "image/x-icon",
            _ => return None,
        };
        fs::read(file).await.ok().filter(|b| !b.is_empty()).map(|b| (kind, b))
    }

    pub fn app_name(&self, p: &Product) -> String {
        format!("{}-app-{}", self.config.name, p.home())
    }

    /// The repository, started from the template, and the person's folder. Safe to repeat.
    pub(crate) async fn create_product(&self, p: &Product) -> Result<()> {
        let repo = self.repo(p.home());
        if git::rev(&repo, "main").await.ok().flatten().is_none() {
            let _ = fs::remove_dir_all(&repo).await;
            must(&self.config.data, &["init", "-q", "--bare", "-b", "main", path(&repo)?]).await?;
            let work = self.config.data.join("work").join(format!("{}-start", p.home()));
            let _ = fs::remove_dir_all(&work).await;
            must(&self.config.data, &["clone", "-q", path(&repo)?, path(&work)?]).await?;
            from_template(&self.config.template, &work, &p.slug, &p.name).await?;
            // The first ticket has the plan's tools from the start.
            let plan = self.store.plans(p.id).await?.into_iter().find(|x| x.state == PlanState::Approved);
            if let Some(tools) = plan.and_then(|x| x.document).map(|d| d.0.tools) {
                manifest::name_tools(&work, &tools).await?;
            }
            must(&work, &["add", "-A"]).await?;
            must(&work, &["commit", "-q", "-m", "Start"]).await?;
            must(&work, &["push", "-q", "origin", "HEAD:refs/heads/main"]).await?;
            let _ = fs::remove_dir_all(&work).await;
        }
        self.store.main_commit(p.id, &must(&repo, &["rev-parse", "main"]).await?).await?;
        self.hand_over(p).await
    }

    /// Takes in a project that already lies in the products folder, with its history.
    pub async fn adopt(&self, folder: &str, key: &str, name: &str) -> Result<Product> {
        let plain = |s: &str| !s.is_empty() && s.len() <= 40 && s.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
        if !plain(folder) || !domain::keys::is_key(key) || name.trim().is_empty() {
            return store::refuse("bad_name", "Give the folder's name (a-z, 0-9 and -), a key of 2 or 3 capital letters and a name.");
        }
        let dir = self.config.products.join(folder);
        let Some(commit) = (if dir.join(".git").exists() { git::rev(&dir, "refs/heads/main").await? } else { None }) else {
            return store::refuse("no_project", format!("There is no Git project with a main branch in the products folder under the name {folder}."));
        };
        let m = match manifest::read(&must(&dir, &["show", "main:mandalia.json"]).await?) {
            Ok(m) => m,
            Err(why) => return store::refuse("bad_manifest", format!("{why:#}")),
        };
        if let Some(why) = self.uses_refusal(folder, ProductKind::App, &m.uses).await? {
            return store::refuse("bad_uses", why);
        }
        let repo = self.repo(folder);
        anyhow::ensure!(!repo.exists(), "a repository with this name is already there");
        must(&self.config.data, &["clone", "-q", "--bare", "--no-hardlinks", "--single-branch", "-b", "main", path(&dir)?, path(&repo)?]).await?;
        let adopt = async {
            crate::libraries::keep_history(&repo, &commit).await?;
            // One that is on GitHub already gets no second repository.
            let has = must(&dir, &["remote", "-v"]).await?.split_whitespace().any(on_github);
            self.store.adopt_product(key, folder, name.trim(), &commit, !has).await
        };
        match adopt.await {
            Ok(p) => Ok(p),
            Err(why) => {
                let _ = fs::remove_dir_all(&repo).await;
                Err(why)
            }
        }
    }

    /// Brings the person's folder up to date, unless they have unsaved changes in it.
    pub(crate) async fn hand_over(&self, p: &Product) -> Result<()> {
        let (repo, dir) = (self.repo(p.home()), self.folder(p).await);
        if !dir.join(".git").exists() {
            if dir.exists() && fs::read_dir(&dir).await?.next_entry().await?.is_some() {
                return self.store.folder_note(p.id, Some("A folder with this name already holds other files, so the finished files are not copied there.")).await;
            }
            must(&self.config.products, &["clone", "-q", path(&repo)?, path(&dir)?]).await?;
            must(&dir, &["remote", "remove", "origin"]).await?;
            // The folder is on the computer's own disk, where file modes and line ends differ.
            must(&dir, &["config", "core.fileMode", "false"]).await?;
            must(&dir, &["config", "core.autocrlf", "false"]).await?;
            return self.store.folder_note(p.id, None).await;
        }
        let clean = must(&dir, &["status", "--porcelain"]).await?.is_empty();
        let on_main = must(&dir, &["rev-parse", "--abbrev-ref", "HEAD"]).await? == "main";
        if !clean || !on_main {
            return self.store.folder_note(p.id, Some("You have unsaved changes in this product's folder, so the newest version is not in it yet.")).await;
        }
        let mut fitted = bring_up_to_date(&repo, &dir).await?;
        if !fitted {
            // The folder has commits of its own. They are joined in first.
            match self.record_take_in(p).await? {
                TakenIn::DoesNotFit(_) => return Ok(()),
                TakenIn::Nothing => {}
                TakenIn::Took(_) | TakenIn::Joined(_) => fitted = bring_up_to_date(&repo, &dir).await?,
            }
        }
        self.store.folder_note(p.id, (!fitted).then_some("This product's folder was changed in a way that does not fit the newest version, so that is not in it.")).await
    }

    /// Commits the person made in their folder become part of main. The caller holds the product's turn.
    pub(crate) async fn take_in(&self, p: &Product) -> Result<()> {
        let taken = self.record_take_in(p).await?;
        let did_not_fit = || async { anyhow::Ok(self.store.product_by_id(p.id).await?.folder_note.is_some_and(|n| n.starts_with(NO_FIT))) };
        // A joined main is ahead of the folder, and a note that no longer holds has to go.
        if matches!(taken, TakenIn::Joined(_)) || (!matches!(taken, TakenIn::DoesNotFit(_)) && did_not_fit().await?) {
            self.hand_over(p).await?;
        }
        Ok(())
    }

    /// `bring_in`, with what it did written down.
    async fn record_take_in(&self, p: &Product) -> Result<TakenIn> {
        let dir = self.folder(p).await;
        if !dir.join(".git").exists() {
            return Ok(TakenIn::Nothing);
        }
        let taken = bring_in(&self.repo(p.home()), &dir, FROM_FOLDER).await?;
        match &taken {
            TakenIn::Nothing => {}
            TakenIn::Took(commit) | TakenIn::Joined(commit) => self.changed_by_hand(p, commit).await?,
            TakenIn::DoesNotFit(files) => self.store.folder_note(p.id, Some(&no_fit(files))).await?,
        }
        Ok(taken)
    }

    /// Main is now `commit`, which holds what the person changed outside mandalia.
    pub(crate) async fn changed_by_hand(&self, p: &Product, commit: &str) -> Result<()> {
        self.store.main_commit(p.id, commit).await?;
        self.store.note(Some(p.id), None, "person", "product.changed_by_hand", serde_json::json!({ "commit": commit })).await
    }

    /// Looks again at every folder that was left with a note or lacks finished work, so that none
    /// waits for the next ticket.
    pub(crate) async fn catch_up_folders(self: &Arc<Self>) -> Result<()> {
        for c in self.store.products().await?.into_iter().filter(|c| c.product.main_commit.is_some()) {
            let e = self.clone();
            // A turn can be held for minutes, so each product waits for its own, beside the loop.
            tokio::spawn(async move {
                let p = c.product;
                if p.folder_due {
                    e.phase(&format!("the folder of {}", p.name), e.settle_folder(p.id)).await;
                }
                let look = async {
                    if p.folder_note.is_none() && !is_behind(&e.repo(p.home()), &e.folder(&p).await).await? {
                        return Ok(());
                    }
                    let _turn = e.turn(p.id).await;
                    e.take_in(&p).await?;
                    e.hand_over(&p).await
                };
                e.phase(&format!("the folder of {}", p.name), look).await;
            });
        }
        Ok(())
    }

    /// The version a ticket's release starts. A main joined from changes made outside mandalia has
    /// not passed the checks until a ticket is checked on it; until then it is the ticket's own
    /// version, or the running one when that already holds it.
    pub(crate) async fn to_release(&self, mut p: Product, merged: Option<&str>) -> Result<Product> {
        let repo = self.repo(p.home());
        let (Some(main), Some(own)) = (&p.main_commit, merged) else { return Ok(p) };
        let tree = must(&repo, &["rev-parse", &format!("{main}^{{tree}}")]).await?;
        // Built is not enough: the files are built before the checks run.
        if !self.tree_dir(&tree).exists() || !self.store.passed_before(&tree).await? {
            p.main_commit = Some(match &p.released_commit {
                Some(released) if git::is_ancestor(&repo, own, released).await? => released.clone(),
                _ => own.to_owned(),
            });
        }
        Ok(p)
    }

    // ---- mandalia itself -------------------------------------------------------------------

    /// Looks which product is mandalia itself: it holds mandalia's code and says so.
    pub(crate) async fn find_itself(&self) -> Result<()> {
        let mut found = 0;
        for p in self.store.products().await?.into_iter().map(|c| c.product).filter(|p| p.main_commit.is_some()) {
            if is_own_way(&self.repo(p.home())).await? && self.manifest(&p, "main").await.is_ok_and(|m| m.mandalia) {
                found = p.id;
                break;
            }
        }
        if self.itself.swap(found, std::sync::atomic::Ordering::Relaxed) != found {
            self.tell("state", None, None);
        }
        Ok(())
    }

    fn is_itself(&self, product: i64) -> bool {
        self.itself.load(std::sync::atomic::Ordering::Relaxed) == product
    }

    /// Where the address of mandalia's own product leads: to the app that answers.
    pub fn own_address(&self, product: i64) -> Option<String> {
        self.is_itself(product).then(|| format!("http://localhost:{}/", self.config.port))
    }

    /// mandalia itself runs for as long as it answers, at the version that is installed.
    pub fn as_it_runs(&self, c: &mut ProductCard) {
        if self.is_itself(c.product.id) {
            (c.itself, c.product.run_state, c.version, c.later) = (true, RunState::Running, Some(env!("CARGO_PKG_VERSION").into()), 0);
        }
    }

    /// Whether this product may say in `mandalia.json` that it is mandalia itself: only one that holds
    /// mandalia's code, and only one.
    pub(crate) async fn may_be_itself(&self, p: &Product) -> Result<bool> {
        Ok(is_own_way(&self.repo(p.home())).await? && (self.is_itself(0) || self.is_itself(p.id)))
    }

    // ---- running ---------------------------------------------------------------------------

    pub(crate) fn app_spec(&self, p: &Product, tree: &str, name: &str) -> Spec {
        Spec {
            name: name.into(),
            kind: "app",
            image: self.config.step_image.clone(),
            labels: vec![("product".into(), p.id.to_string()), ("tree".into(), tree.into())],
            mounts: vec![(format!("{}:trees/{tree}", self.volume("data")), "/app".into(), true), (self.volume(&format!("app-{}", p.home())), "/data".into(), false)],
            env: vec![("HOME".into(), "/tmp".into()), ("PORT".into(), PORT.to_string()), ("DATA_DIR".into(), "/data".into())],
            cpus: 1,
            memory_gb: 1,
            workdir: "/app".into(),
            ..Spec::default()
        }
    }

    /// Starts the version at main in place of the one that runs. With `keeps_stop`, as for a
    /// version's number that nobody asked to see run, a product the person stopped is left stopped;
    /// its checks have started this very commit once.
    pub(crate) async fn release(self: &Arc<Self>, p: &Product, keeps_stop: bool) -> Result<Done> {
        let commit = p.main_commit.clone().context("nothing to release")?;
        self.find_itself().await?;
        // Read anew each time: the person may press Stop during the checks or the start.
        let stopped = async || anyhow::Ok(keeps_stop && !crate::versions::starts(self.store.product_by_id(p.id).await?.run_state));
        let mut started = Ok(None);
        if !stopped().await? {
            started = self.launch(p, &commit).await;
        }
        // A stop takes the app away while it starts, which is no fault of the version.
        let failed = if stopped().await? { None } else { started? };
        match failed {
            None => {
                // Of mandalia itself this was a trial: the app that is used is not this one.
                if self.is_itself(p.id) {
                    self.close(p).await;
                }
                // First, so that no version is ever the released one without being written down.
                crate::libraries::keep_released(&self.repo(p.home()), &commit).await?;
                if self.store.released(p.id, &commit, keeps_stop).await? {
                    self.close(p).await;
                }
                self.hand_over(p).await?;
                let m = self.manifest(p, &commit).await?;
                let timers: Vec<_> = m.schedules.into_iter().map(|t| (t.name, t.cron, t.timezone, t.command, t.files_ticket.map(|f| serde_json::json!(f)))).collect();
                self.store.sync_schedules(p.id, &timers).await?;
                if p.publish_auto && p.public_url.is_some() {
                    self.start_publishing(&self.store.product_by_id(p.id).await?);
                }
                self.phase("libraries", self.update_libraries()).await;
                self.tell("state", Some(p.id), None);
                Ok(Done::ok())
            }
            Some(why) => {
                // The work is finished all the same. A folder that cannot be updated is looked at
                // again later, and must not hide why the version did not start.
                if let Err(e) = self.hand_over(p).await {
                    eprintln!("{}: {e:#}", p.name);
                }
                if let Some(old) = p.released_commit.as_ref().filter(|_| !self.is_itself(p.id)) {
                    self.launch(p, old).await?;
                    if stopped().await? {
                        self.close(p).await;
                    }
                }
                Ok(Done::work("release", format!("The new version did not start.\n{why}")))
            }
        }
    }

    pub(crate) async fn manifest(&self, p: &Product, commit: &str) -> Result<manifest::Manifest> {
        manifest::read(&must(&self.repo(p.home()), &["show", &format!("{commit}:mandalia.json")]).await?)
    }

    /// None when it runs and answers, otherwise what it said.
    async fn launch(&self, p: &Product, commit: &str) -> Result<Option<String>> {
        let tree = must(&self.repo(p.home()), &["rev-parse", &format!("{commit}^{{tree}}")]).await?;
        anyhow::ensure!(self.tree_dir(&tree).exists(), "the built files of this version are gone");
        let m = self.manifest(p, commit).await?;
        let name = self.app_name(p);
        let mut s = self.app_spec(p, &tree, &name);
        // Before the old one is stopped. Trouble with it is the computer's, not the version's.
        if let Err(why) = self.equip(&mut s, &m.tools, None).await {
            // A fixed set that is not here is told as it was before; it is not made by this computer.
            return if matches!(m.tools, manifest::Tools::Named { .. }) { Err(why) } else { Ok(Some(format!("{why:#}"))) };
        }
        self.docker.remove(&name).await;
        let data = self.volume(&format!("app-{}", p.home()));
        self.docker.volume(&data).await?;
        let mount = format!("type=volume,src={data},dst=/data");
        let o = self.docker.helper("none", &mount, &self.config.step_image, &["chown", "1000:1000", "/data"], Duration::from_secs(60)).await?;
        anyhow::ensure!(o.ok, "{}", o.stderr);
        let engine = format!("{}-engine", self.config.name);
        // Made anew when the person allows or stops internet use.
        self.docker.network(&name, !p.internet, &[(&engine, "engine")]).await?;
        s.network = Some(name.clone());
        s.command = vec!["sh".into(), "-c".into(), format!("exec {}", m.run.command)];
        self.give_ways(&mut s, &m.uses).await?;
        s.secrets = self.saved_keys(p).await?;
        self.starting_one(self.start_app(&mut s, &m.run)).await?;
        if self.answers(&name, &m.run.health).await? {
            return Ok(None);
        }
        let said = self.last_words(&name, 60).await;
        self.close(p).await;
        let said = said?;
        Ok(Some(if said.trim().is_empty() { "It did not answer within 30 seconds.".into() } else { said }))
    }

    /// Gives the app what it asks for, as far as this computer can, and starts it.
    async fn start_app(&self, s: &mut Spec, run: &manifest::Run) -> Result<()> {
        let _one = self.starting.lock().await;
        if run.processors.is_some() || run.memory_gb.is_some() {
            let held = self.docker.list("app").await?.iter().filter(|c| c.running).fold((0, 0), |h, c| (h.0 + c.holds.0, h.1 + c.holds.1));
            (s.cpus, s.memory_gb) = crate::share((run.processors, run.memory_gb), self.docker.size().await, held);
            s.labels.extend([("cpus".into(), s.cpus.to_string()), ("memory".into(), s.memory_gb.to_string())]);
        }
        self.docker.start_app(s, run.graphics_card == Some(true)).await
    }

    /// Whether the app in this container answers within 30 seconds, and has not ended.
    pub(crate) async fn answers(&self, container: &str, health: &str) -> Result<bool> {
        for _ in 0..60 {
            tokio::time::sleep(Duration::from_millis(500)).await;
            if healthy(container, health).await {
                return Ok(true);
            }
            if self.docker.ended(container).await?.is_some() {
                break;
            }
        }
        Ok(false)
    }

    pub async fn start_product(&self, p: &Product) -> Result<()> {
        let Some(commit) = &p.released_commit else { return store::refuse("not_built", "There is nothing to open yet. The first version is still being built.") };
        if self.is_itself(p.id) {
            return Ok(());
        }
        self.store.run_state(p.id, RunState::Starting).await?;
        self.tell("state", Some(p.id), None);
        let r = self.launch(p, commit).await;
        let state = match r {
            Ok(None) => RunState::Running,
            Ok(Some(_)) => RunState::Broken,
            // Docker refused something, such as a network. It is not left looking as if it starts.
            Err(_) => RunState::Stopped,
        };
        if state != RunState::Running {
            self.close(p).await;
        }
        self.store.run_state(p.id, state).await?;
        self.tell("state", Some(p.id), None);
        let r = r?;
        match r {
            None => Ok(()),
            Some(why) => store::refuse("did_not_start", format!("{} did not start. {}", p.name, crate::run::tail(&why, 300))),
        }
    }

    pub async fn stop_product(&self, p: &Product) -> Result<()> {
        self.store.run_state(p.id, RunState::Stopped).await?;
        self.close(p).await;
        self.tell("state", Some(p.id), None);
        Ok(())
    }

    /// Removes a product's app and its network. The next start makes both anew.
    pub(crate) async fn close(&self, p: &Product) {
        self.docker.close(&self.app_name(p), &format!("{}-engine", self.config.name)).await;
    }

    /// Removes everything of ours. The person's folder stays.
    pub async fn remove_product(&self, p: &Product) -> Result<()> {
        for t in self.store.tickets(&store::tickets::Filter { product: Some(p.key.clone()), ..Default::default() }).await? {
            self.stop_ticket(t.id).await?;
        }
        for a in self.store.running().await?.into_iter().filter(|a| a.product_id == p.id) {
            self.store.finish(a.id, Outcome::Stopped, &store::work::End::default()).await?;
            self.docker.remove(&self.step_name(a.id)).await;
        }
        self.store.remove_product(p.id).await?;
        self.store.solved(&crate::hunt::problem(p.id)).await?;
        self.close(p).await;
        self.remove_keys(p).await?;
        // The repository and saved data are kept beside the backups, in case this was a mistake.
        let kept = self.config.data.join("backups").join("removed");
        fs::create_dir_all(&kept).await?;
        let _ = fs::rename(self.repo(p.home()), kept.join(format!("{}-{}.git", p.slug, p.id))).await;
        let _ = fs::remove_dir_all(self.config.data.join("work").join(p.home())).await;
        self.tell("state", Some(p.id), None);
        Ok(())
    }

    /// An update makes the engine anew, and the new one is on none of the running products' networks.
    /// The products are left running. One that fails does not keep the others, or mandalia, waiting.
    pub async fn rejoin_products(&self) -> Result<()> {
        let engine = format!("{}-engine", self.config.name);
        for c in self.docker.list("app").await?.into_iter().filter(|c| c.running) {
            // A product's network has the name of its container.
            match self.docker.join(&c.name, &engine, "engine").await {
                Ok(true) => {}
                // Without its container, `watch_products` starts it again, network and all.
                Ok(false) => self.docker.remove(&c.name).await,
                Err(why) => eprintln!("{}: {why:#}", c.name),
            }
        }
        self.rejoin_steps().await
    }

    /// Starts what should run and does not, and anew what runs with other keys than are saved. Too
    /// many crashes in an hour stop it and file a bug.
    pub(crate) async fn watch_products(self: &Arc<Self>) -> Result<()> {
        // First: it also notes a Docker that does not answer.
        self.recount().await?;
        let seen = self.docker.list("app").await?;
        self.find_itself().await?;
        let busy: std::collections::HashSet<i64> = self.store.running().await?.iter().filter(|a| matches!(a.kind, StepKind::Release | StepKind::Version)).map(|a| a.product_id).collect();
        for c in self.store.products().await? {
            let p = c.product;
            let name = self.app_name(&p);
            let up = seen.iter().find(|s| s.name == name && s.running);
            // Only one that asks for a key, or has one, is looked into while it runs.
            let keyed = up.is_some_and(|s| s.keyed) || p.sources.iter().any(|s| s.key.is_some());
            let up = up.is_some();
            if self.is_itself(p.id) {
                // No copy of mandalia is kept running, so it takes no memory.
                if !busy.contains(&p.id) && seen.iter().any(|s| s.name == name) {
                    self.close(&p).await;
                }
                continue;
            }
            // Attempt ids are positive, so a product under repair is noted as a negative one.
            if p.run_state != RunState::Running || (up && !keyed) || busy.contains(&p.id) || !locked(&self.live).insert(-p.id) {
                continue;
            }
            let e = self.clone();
            tokio::spawn(async move {
                let done = if up { e.renew_keys(&p).await } else { e.revive(&p, seen_dead(&name, &e).await).await };
                if let Err(why) = done {
                    eprintln!("{}: {why:#}", p.name);
                }
                locked(&e.live).remove(&-p.id);
            });
        }
        Ok(())
    }

    async fn revive(&self, p: &Product, crashed: bool) -> Result<()> {
        if crashed {
            let said = self.last_words(&self.app_name(p), 60).await?;
            if self.store.crash(p.id).await? > 3 {
                self.store.run_state(p.id, RunState::Broken).await?;
                self.close(p).await;
                self.store
                    .add_ticket(
                        &store::tickets::NewTicket {
                            product: p.key.clone(),
                            title: format!("Fix {} crashing repeatedly", p.name),
                            body: Some(format!("It stopped more than three times within an hour. Its last words:\n\n{said}")),
                            kind: Some(TicketType::Bug),
                            priority: Some(Priority::Highest),
                            status: Some(Status::Todo),
                            estimate: Some(3),
                            ..store::tickets::NewTicket::default()
                        },
                        "mandalia",
                    )
                    .await?;
                self.tell("state", Some(p.id), None);
                return Ok(());
            }
        }
        self.start_product(p).await
    }
}

async fn healthy(container: &str, at: &str) -> bool {
    let look = async {
        // A test's containers are not there, so it answers for them.
        let host = if cfg!(test) { "127.0.0.77" } else { container };
        let mut c = tokio::net::TcpStream::connect((host, PORT)).await?;
        c.write_all(format!("GET {at} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n").as_bytes()).await?;
        let mut b = [0u8; 12];
        c.read_exact(&mut b).await?;
        std::io::Result::Ok(b.starts_with(b"HTTP/1.1 2"))
    };
    tokio::time::timeout(Duration::from_secs(3), look).await.is_ok_and(|r| r.unwrap_or(false))
}

/// After a restart of the computer the container is simply gone or stopped; that is no crash.
async fn seen_dead(name: &str, e: &Engine) -> bool {
    matches!(e.docker.ended(name).await, Ok(Some((code, _))) if code != 0 && code != 137 && code != 143 && code != 255)
}

/// Whether the address of a Git remote points to github.com.
fn on_github(url: &str) -> bool {
    let rest = url.split_once("://").map_or(url, |x| x.1);
    let host = rest.split('/').next().and_then(|h| h.rsplit('@').next()).and_then(|h| h.split(':').next()).unwrap_or_default().to_ascii_lowercase();
    host == "github.com" || host.ends_with(".github.com")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    /// A product's repository and the person's folder, both at one version of `page.txt`.
    async fn product(name: &str) -> (PathBuf, PathBuf, PathBuf) {
        git::prepare().await.unwrap();
        let base = std::env::temp_dir().join(format!("mandalia-folder-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base).await;
        let (repo, dir, work) = (base.join("repo.git"), base.join("folder"), base.join("work"));
        fs::create_dir_all(&base).await.unwrap();
        must(&base, &["init", "-q", "--bare", "-b", "main", path(&repo).unwrap()]).await.unwrap();
        must(&base, &["clone", "-q", path(&repo).unwrap(), path(&work).unwrap()]).await.unwrap();
        commit(&work, "page.txt", "start\n").await;
        must(&work, &["push", "-q", "origin", "main"]).await.unwrap();
        must(&base, &["clone", "-q", path(&repo).unwrap(), path(&dir).unwrap()]).await.unwrap();
        (base, repo, dir)
    }

    async fn commit(at: &Path, file: &str, text: &str) {
        fs::write(at.join(file), text).await.unwrap();
        must(at, &["add", "-A"]).await.unwrap();
        must(at, &["commit", "-q", "-m", file]).await.unwrap();
    }

    /// A ticket lands: main of the repository moves on.
    async fn ticket(base: &Path, file: &str, text: &str) {
        let work = base.join("work");
        must(&work, &["pull", "-q", "--ff-only", "origin", "main"]).await.unwrap();
        commit(&work, file, text).await;
        must(&work, &["push", "-q", "origin", "main"]).await.unwrap();
    }

    async fn head(at: &Path) -> String {
        must(at, &["rev-parse", "main"]).await.unwrap()
    }

    async fn update_folder(repo: &Path, dir: &Path) {
        assert!(bring_up_to_date(repo, dir).await.unwrap());
    }

    #[tokio::test]
    async fn a_change_by_hand_and_a_finished_ticket_are_both_kept() {
        let (base, repo, dir) = product("both").await;
        assert_eq!(bring_in(&repo, &dir, FROM_FOLDER).await.unwrap(), TakenIn::Nothing);
        commit(&dir, "mine.txt", "mine").await;
        ticket(&base, "ticket.txt", "ticket").await;
        let (ours, theirs) = (head(&repo).await, head(&dir).await);
        let TakenIn::Joined(joined) = bring_in(&repo, &dir, FROM_FOLDER).await.unwrap() else { panic!("not joined") };
        assert_eq!(head(&repo).await, joined);
        assert_eq!(must(&repo, &["log", "-1", "--format=%P", "main"]).await.unwrap(), format!("{ours} {theirs}"));
        update_folder(&repo, &dir).await;
        assert_eq!(head(&dir).await, joined);
        assert!(dir.join("mine.txt").exists() && dir.join("ticket.txt").exists());
        assert_eq!(bring_in(&repo, &dir, FROM_FOLDER).await.unwrap(), TakenIn::Nothing);
        // A commit on a folder that is up to date is taken in as it is.
        commit(&dir, "more.txt", "more").await;
        assert_eq!(bring_in(&repo, &dir, FROM_FOLDER).await.unwrap(), TakenIn::Took(head(&dir).await));
        fs::remove_dir_all(base).await.unwrap();
    }

    #[tokio::test]
    async fn a_folder_that_parted_earlier_is_joined_too() {
        let (base, repo, dir) = product("parted").await;
        commit(&dir, "mine.txt", "mine").await;
        ticket(&base, "ticket.txt", "ticket").await;
        must(&repo, &["fetch", "-q", path(&dir).unwrap(), "main"]).await.unwrap();
        assert!(matches!(bring_in(&repo, &dir, FROM_FOLDER).await.unwrap(), TakenIn::Joined(_)));
        update_folder(&repo, &dir).await;
        assert!(dir.join("mine.txt").exists() && dir.join("ticket.txt").exists());
        fs::remove_dir_all(base).await.unwrap();
    }

    #[tokio::test]
    async fn a_change_by_hand_that_does_not_fit_moves_nothing() {
        let (base, repo, dir) = product("clash").await;
        commit(&dir, "page.txt", "mine\n").await;
        ticket(&base, "page.txt", "ticket\n").await;
        let (ours, theirs) = (head(&repo).await, head(&dir).await);
        assert_eq!(bring_in(&repo, &dir, FROM_FOLDER).await.unwrap(), TakenIn::DoesNotFit("page.txt".into()));
        assert_eq!((head(&repo).await, head(&dir).await), (ours, theirs));
        assert_eq!(fs::read_to_string(dir.join("page.txt")).await.unwrap(), "mine\n");
        assert!(no_fit("page.txt").starts_with(NO_FIT) && no_fit("page.txt").contains("page.txt"));
        // Taking the change back makes the two fit again.
        commit(&dir, "page.txt", "start\n").await;
        assert!(matches!(bring_in(&repo, &dir, FROM_FOLDER).await.unwrap(), TakenIn::Joined(_)));
        update_folder(&repo, &dir).await;
        assert_eq!(fs::read_to_string(dir.join("page.txt")).await.unwrap(), "ticket\n");
        fs::remove_dir_all(base).await.unwrap();
    }

    #[tokio::test]
    async fn a_fetch_for_another_ticket_meanwhile_does_not_reach_main() {
        let (base, repo, dir) = product("meanwhile").await;
        ticket(&base, "ticket.txt", "ticket").await;
        update_folder(&repo, &dir).await;
        let other = base.join("other");
        must(&base, &["clone", "-q", path(&repo).unwrap(), path(&other).unwrap()]).await.unwrap();
        commit(&other, "unfinished.txt", "x").await;
        let start = head(&repo).await;
        let looked = std::sync::atomic::AtomicBool::new(false);
        let looks = async {
            for _ in 0..200 {
                assert_eq!(bring_in(&repo, &dir, FROM_FOLDER).await.unwrap(), TakenIn::Nothing);
                assert_eq!(head(&repo).await, start);
            }
            looked.store(true, std::sync::atomic::Ordering::Relaxed);
        };
        // Tickets built side by side keep their work in the same repository.
        let keeps = async {
            while !looked.load(std::sync::atomic::Ordering::Relaxed) {
                must(&repo, &["fetch", "-q", path(&other).unwrap(), "+HEAD:refs/heads/t/X-1"]).await.unwrap();
            }
        };
        tokio::join!(looks, keeps);
        fs::remove_dir_all(base).await.unwrap();
    }

    #[tokio::test]
    async fn a_fetch_by_the_person_meanwhile_does_not_reach_the_folder() {
        let (base, repo, dir) = product("fetching").await;
        let other = base.join("other");
        must(&base, &["clone", "-q", path(&repo).unwrap(), path(&other).unwrap()]).await.unwrap();
        for i in 0..40 {
            ticket(&base, "ticket.txt", &format!("{i}\n")).await;
            // Unfinished work on top of what just landed, so that a fast-forward to it would fit.
            must(&other, &["fetch", "-q", "origin"]).await.unwrap();
            must(&other, &["reset", "-q", "--hard", "origin/main"]).await.unwrap();
            commit(&other, "unfinished.txt", "x").await;
            let updated = std::sync::atomic::AtomicBool::new(false);
            let update = async {
                update_folder(&repo, &dir).await;
                updated.store(true, std::sync::atomic::Ordering::Relaxed);
            };
            let fetches = async {
                while !updated.load(std::sync::atomic::Ordering::Relaxed) {
                    must(&dir, &["fetch", "-q", path(&other).unwrap(), "main"]).await.unwrap();
                }
            };
            tokio::join!(update, fetches);
            assert_eq!(head(&dir).await, head(&repo).await);
            assert!(!dir.join("unfinished.txt").exists());
        }
        fs::remove_dir_all(base).await.unwrap();
    }

    #[tokio::test]
    async fn a_folder_that_lacks_finished_work_is_noticed() {
        let (base, repo, dir) = product("behind").await;
        assert!(!is_behind(&repo, &dir).await.unwrap());
        ticket(&base, "ticket.txt", "ticket").await;
        assert!(is_behind(&repo, &dir).await.unwrap());
        update_folder(&repo, &dir).await;
        assert!(!is_behind(&repo, &dir).await.unwrap());
        commit(&dir, "mine.txt", "mine").await;
        assert!(!is_behind(&repo, &dir).await.unwrap());
        ticket(&base, "more.txt", "more").await;
        assert!(is_behind(&repo, &dir).await.unwrap());
        // A folder the person removed is not made again.
        fs::remove_dir_all(&dir).await.unwrap();
        assert!(!is_behind(&repo, &dir).await.unwrap());
        fs::remove_dir_all(base).await.unwrap();
    }

    // ---- mandalia itself, with a database of its own and a stand-in for docker -------------

    const RUN: &str = r#""checks":[{"name":"t","run":"true"}],"run":{"command":"node stand-in.mjs","health":"/h","pages":"dist"}}"#;

    struct World {
        e: Arc<Engine>,
        base: PathBuf,
    }

    impl World {
        async fn new(name: &str) -> World {
            git::prepare().await.unwrap();
            let server = std::env::var("TEST_DATABASE_URL").expect("run these with sh tools/database-tests.sh");
            let mut c = <sqlx::PgConnection as sqlx::Connection>::connect(&server).await.unwrap();
            sqlx::query(sqlx::AssertSqlSafe(format!("create database {name}"))).execute(&mut c).await.unwrap();
            let (address, options) = server.split_once('?').unwrap_or((&server, ""));
            let store = store::Store::open(&format!("{}/{name}?{options}", address.rsplit_once('/').unwrap().0)).await.unwrap();
            let base = std::env::temp_dir().join(format!("mandalia-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&base).await;
            for d in ["data/repos", "data/trees", "data/logs", "data/runs", "products"] {
                fs::create_dir_all(base.join(d)).await.unwrap();
            }
            // Notes every call, and keeps the name of the one app that is up.
            let at = base.display();
            let script = format!(
                "echo \"$*\" >> {at}/calls\ncase \"$1 $2\" in\n'run -d') echo \"$4\" > {at}/up ;;\n'rm -f') [ \"$3\" != \"$(cat {at}/up 2>/dev/null)\" ] || rm {at}/up ;;\n'network inspect') exit 1 ;;\n'container inspect') case \"$*\" in *mandalia.check*) exit 1 ;; *mandalia.keys*) echo '{{\"id\":\"x\",\"env\":[],\"keys\":\"\"}}'; exit ;; esac; echo 'false 0 false' ;;\nesac\nif [ \"$1\" = ps ] && [ -f {at}/up ]; then printf '%s\\trunning\\t\\t\\n' \"$(cat {at}/up)\"; fi\n"
            );
            fs::write(base.join("docker.sh"), script).await.unwrap();
            let config = crate::Config {
                name: "t".into(),
                data: base.join("data"),
                products: base.join("products"),
                step_image: "step:1".into(),
                template: base.clone(),
                scripted: true,
                port: 7700,
                claude_of: "t".into(),
            };
            let mut e = Engine::new(store, config);
            Arc::get_mut(&mut e).unwrap().docker.program = vec!["sh".into(), base.join("docker.sh").display().to_string()];
            World { e, base }
        }

        /// The folder a product's commits are made in.
        fn work(&self, slug: &str) -> PathBuf {
            self.base.join(slug)
        }

        async fn commit(&self, slug: &str, file: &str, text: &str, title: &str) -> String {
            let work = self.work(slug);
            fs::create_dir_all(work.join(file).parent().unwrap()).await.unwrap();
            fs::write(work.join(file), text).await.unwrap();
            must(&work, &["add", "-A"]).await.unwrap();
            must(&work, &["commit", "-q", "-m", title]).await.unwrap();
            let commit = must(&work, &["rev-parse", "HEAD"]).await.unwrap();
            let repo = self.e.repo(slug);
            must(&repo, &["fetch", "-q", path(&work).unwrap(), "+HEAD:refs/heads/main"]).await.unwrap();
            commit
        }

        /// A released product. `code` says whether it holds mandalia's code.
        async fn product(&self, slug: &str, key: &str, manifest: &str, code: bool) -> Product {
            let (work, repo) = (self.work(slug), self.e.repo(slug));
            must(&self.base, &["init", "-q", "-b", "main", path(&work).unwrap()]).await.unwrap();
            must(&self.base, &["init", "-q", "--bare", "-b", "main", path(&repo).unwrap()]).await.unwrap();
            if code {
                self.commit(slug, "release/auto.mjs", "", "Start").await;
            }
            let commit = self.commit(slug, "mandalia.json", manifest, "Describe it").await;
            fs::create_dir_all(self.e.tree_dir(&must(&repo, &["rev-parse", "main^{tree}"]).await.unwrap())).await.unwrap();
            let p = self.e.store.adopt_product(key, slug, slug, &commit, true).await.unwrap();
            self.e.store.released(p.id, &commit, false).await.unwrap();
            self.e.store.product_by_id(p.id).await.unwrap()
        }

        async fn calls(&self) -> Vec<String> {
            let text = fs::read_to_string(self.base.join("calls")).await.unwrap_or_default();
            let _ = fs::remove_file(self.base.join("calls")).await;
            text.lines().map(str::to_owned).collect()
        }

        fn copy_is_up(&self) -> bool {
            self.base.join("up").exists()
        }

        async fn card(&self, id: i64) -> ProductCard {
            let mut c = self.e.store.products().await.unwrap().into_iter().find(|c| c.product.id == id).unwrap();
            self.e.as_it_runs(&mut c);
            c
        }
    }

    impl World {
        /// The stand-in keeps what an app is given: it says so when asked, and prints it as the app's
        /// last words.
        async fn notes_keys(&self, [a, b]: [&str; 2]) {
            let at = self.base.display();
            let script = fs::read_to_string(self.base.join("docker.sh")).await.unwrap();
            let notes = format!(
                r#"case "$*" in
*mandalia.kind=app*) if [ "$1" = run ]; then echo "given ${a} ${b}" >> {at}/given; keys=$(echo "$*" | sed -n 's/.*mandalia\.keys=\([^ ]*\).*/\1/p'); printf '{{"id":"x","env":["{a}=%s","{b}=%s"],"keys":"%s"}}' "${a}" "${b}" "$keys" > {at}/env; fi ;;
'container inspect '*mandalia.keys*) cat {at}/env; exit ;;
'logs '*) cat {at}/given ;;
esac
"#
            );
            fs::write(self.base.join("docker.sh"), notes + &script).await.unwrap();
            fs::write(self.base.join("env"), r#"{"id":"x","env":[],"keys":""}"#).await.unwrap();
        }
    }

    /// Answers as a product's app does, where a test's containers are looked for. There is one such
    /// address, so tests that ask for it take turns: each has it until its runtime ends.
    async fn an_app_that_answers() {
        static TURN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
        let turn = TURN.lock().await;
        // In this order: what holds both closes the listener before it gives up the turn.
        let held = (tokio::net::TcpListener::bind(("127.0.0.77", PORT)).await.unwrap(), turn);
        tokio::spawn(async move {
            let (l, _) = &held;
            while let Ok((mut s, _)) = l.accept().await {
                let _ = s.read(&mut [0; 1024]).await;
                let _ = s.write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 0\r\n\r\n").await;
            }
        });
    }

    #[tokio::test]
    #[ignore = "needs a database"]
    async fn github_adopted_products_are_on_unless_they_have_a_repository() {
        let w = World::new("adopted_github").await;
        // "#" stands for the at sign: written out, the search before sending takes these for email addresses.
        let cases = [
            ("none", "AAA", None, true),
            ("elsewhere", "BBB", Some("https://gitlab.com/me/github.com.git"), true),
            ("lookalike", "CCC", Some("git#github.com.example:me/it.git"), true),
            ("web", "DDD", Some("https://me#GitHub.com/me/it.git"), false),
            ("short", "EEE", Some("git#github.com:me/it.git"), false),
            ("long", "FFF", Some("ssh://git#ssh.github.com:443/me/it.git"), false),
        ];
        for (folder, key, remote, on) in cases {
            let dir = w.e.config.products.join(folder);
            fs::create_dir_all(&dir).await.unwrap();
            must(&dir, &["init", "-q", "-b", "main"]).await.unwrap();
            fs::write(dir.join("mandalia.json"), format!(r#"{{"schema":1,{RUN}"#)).await.unwrap();
            must(&dir, &["add", "-A"]).await.unwrap();
            must(&dir, &["commit", "-q", "-m", "Start"]).await.unwrap();
            if let Some(url) = remote {
                // Not only a remote named origin counts.
                must(&dir, &["remote", "add", "upstream", &url.replace('#', "@")]).await.unwrap();
            }
            let p = w.e.adopt(folder, key, folder).await.unwrap();
            assert_eq!(p.github, on, "{folder}");
        }
    }

    #[tokio::test]
    #[ignore = "needs a database"]
    async fn a_product_alone_is_given_its_key_and_what_it_says_is_kept_without_it() {
        let w = World::new("product_keys").await;
        let p = w.product("shop", "SHP", &format!(r#"{{"schema":1,{RUN}"#), false).await;
        let value = ["made", "up", "value"].join("-");
        let key = domain::sources::SourceKey { name: "SERVICE_KEY".into(), from: "Free.".into() };
        w.e.store.add_source(p.id, &domain::sources::Source { host: "boundrift.com".into(), purpose: "Prices.".into(), key: Some(key) }).await.unwrap();
        w.notes_keys(["SERVICE_KEY", "OTHER_KEY"]).await;
        let p = w.e.store.product_by_id(p.id).await.unwrap();
        assert!(w.e.save_key(&p, "OTHER_KEY", &value).await.is_err() && w.e.save_key(&p, "SERVICE_KEY", "a\nb").await.is_err());
        w.e.store.run_state(p.id, RunState::Stopped).await.unwrap();
        w.e.save_key(&p, "SERVICE_KEY", &value).await.unwrap();
        let file = w.e.config.data.join("secrets/products/shop/SERVICE_KEY");
        assert_eq!(std::os::unix::fs::PermissionsExt::mode(&fs::metadata(&file).await.unwrap().permissions()) & 0o777, 0o600);
        assert!(w.e.keys(&p).await.unwrap()[0].saved);

        // A copy beside a step is given none.
        let beside = w.e.app_spec(&p, "tree", "beside");
        assert!(beside.secrets.is_empty() && beside.env.iter().all(|(k, _)| k != "SERVICE_KEY"));

        for _ in 0..4 {
            // Started anew it answers only while another test's stand-in for an app is up.
            if let Err(e) = w.e.revive(&w.e.store.product_by_id(p.id).await.unwrap(), true).await {
                let why = format!("{e:#}");
                assert!(why.contains("[key]") && !why.contains(&value), "{why}");
            }
        }
        let calls = w.calls().await.join("\n");
        assert!(calls.contains("-e SERVICE_KEY") && !calls.contains(&value), "{calls}");
        assert!(fs::read_to_string(w.base.join("given")).await.unwrap().contains(&value));
        let bug = w.e.store.tickets(&store::tickets::Filter { product: Some("SHP".into()), ..Default::default() }).await.unwrap().remove(0);
        assert!(bug.body.contains("[key]") && !bug.body.contains(&value), "{}", bug.body);

        w.e.remove_product(&w.e.store.product_by_id(p.id).await.unwrap()).await.unwrap();
        assert!(!file.exists());
    }

    #[tokio::test]
    #[ignore = "needs a database"]
    async fn keys_that_change_while_a_product_starts_reach_it_and_the_old_one_stays_hidden() {
        let w = World::new("product_keys_starting").await;
        let p = w.product("club", "CLB", &format!(r#"{{"schema":1,{RUN}"#), false).await;
        for (host, name) in [("boundrift.com", "A_KEY"), ("quillmarsh.com", "B_KEY")] {
            let key = domain::sources::SourceKey { name: name.into(), from: "Free.".into() };
            w.e.store.add_source(p.id, &domain::sources::Source { host: host.into(), purpose: "Books.".into(), key: Some(key) }).await.unwrap();
        }
        w.notes_keys(["A_KEY", "B_KEY"]).await;
        let now = async || w.e.store.product_by_id(p.id).await.unwrap();
        let [first, second, other] = ["first", "second", "other"].map(|v| ["made", "up", v].join("-"));
        w.e.store.run_state(p.id, RunState::Stopped).await.unwrap();
        w.e.save_key(&now().await, "A_KEY", &first).await.unwrap();
        // Without an app that answers the start fails, but the container was given the first key.
        let _ = w.e.start_product(&now().await).await;

        w.e.store.run_state(p.id, RunState::Starting).await.unwrap();
        w.e.save_key(&now().await, "B_KEY", &other).await.unwrap();
        w.e.save_key(&now().await, "A_KEY", &second).await.unwrap();
        // What it prints is cleaned of what it holds, not of what is saved by now.
        assert_eq!(w.e.last_words("t-app-club", 60).await.unwrap().trim(), "given [key]");

        // Once it runs, it is started anew with both.
        w.e.store.run_state(p.id, RunState::Running).await.unwrap();
        fs::write(w.base.join("up"), "t-app-club\n").await.unwrap();
        w.e.watch_products().await.unwrap();
        for _ in 0..200 {
            if locked(&w.e.live).is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let given = fs::read_to_string(w.base.join("given")).await.unwrap();
        assert_eq!(given.lines().last(), Some(format!("given {second} {other}").as_str()), "{given}");
    }

    #[tokio::test]
    #[ignore = "needs a database"]
    async fn a_stop_before_or_during_the_start_of_a_version_is_kept() {
        an_app_that_answers().await;
        let w = World::new("version_stopped").await;
        let p = w.product("club", "CLB", &format!(r#"{{"schema":1,{RUN}"#), false).await;
        let now = async || w.e.store.product_by_id(p.id).await.unwrap();
        let next = async |text: &str| {
            let commit = w.commit("club", "page.txt", text, text).await;
            fs::create_dir_all(w.e.tree_dir(&must(&w.e.repo("club"), &["rev-parse", "main^{tree}"]).await.unwrap())).await.unwrap();
            w.e.store.main_commit(p.id, &commit).await.unwrap();
            commit
        };

        // Stopped since the step read the product: nothing is started.
        let commit = next("one").await;
        let mut before = now().await;
        before.run_state = RunState::Running;
        w.e.store.run_state(p.id, RunState::Stopped).await.unwrap();
        w.calls().await;
        assert_eq!(w.e.release(&before, true).await.unwrap().outcome, Outcome::Ok);
        assert!(!w.calls().await.iter().any(|c| c.starts_with("run -d")));
        let after = now().await;
        assert_eq!((after.run_state, after.released_commit), (RunState::Stopped, Some(commit)));

        // Stopped while the app is being started: what was started is closed.
        let commit = next("two").await;
        w.e.store.run_state(p.id, RunState::Running).await.unwrap();
        let held = w.e.starting.lock().await;
        let (e, started) = (w.e.clone(), now().await);
        let release = tokio::spawn(async move { e.release(&started, true).await });
        while !w.calls().await.iter().any(|c| c.starts_with("network create")) {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        w.e.stop_product(&now().await).await.unwrap();
        drop(held);
        assert_eq!(release.await.unwrap().unwrap().outcome, Outcome::Ok);
        assert!(w.calls().await.iter().any(|c| c.starts_with("run -d")));
        assert!(!w.copy_is_up());
        let after = now().await;
        assert_eq!((after.run_state, after.released_commit), (RunState::Stopped, Some(commit)));
    }

    #[tokio::test]
    #[ignore = "needs a database"]
    async fn a_product_gets_its_new_key_also_when_the_page_that_saved_it_is_closed() {
        let w = World::new("product_keys_closed").await;
        let p = w.product("club", "CLB", &format!(r#"{{"schema":1,{RUN}"#), false).await;
        let key = domain::sources::SourceKey { name: "A_KEY".into(), from: "Free.".into() };
        w.e.store.add_source(p.id, &domain::sources::Source { host: "boundrift.com".into(), purpose: "Books.".into(), key: Some(key) }).await.unwrap();
        w.notes_keys(["A_KEY", "B_KEY"]).await;
        // Closing the app takes a while, so that the request can end in the middle of it.
        let script = fs::read_to_string(w.base.join("docker.sh")).await.unwrap();
        fs::write(w.base.join("docker.sh"), format!("[ \"$1\" != rm ] || sleep 0.5\n{script}")).await.unwrap();
        for value in ["first", "second"].map(|v| ["made", "up", v].join("-")) {
            fs::write(w.base.join("up"), "t-app-club\n").await.unwrap();
            w.e.store.run_state(p.id, RunState::Running).await.unwrap();
            let (e, p, new) = (w.e.clone(), w.e.store.product_by_id(p.id).await.unwrap(), value.clone());
            let id = p.id;
            let request = tokio::spawn(async move { e.save_key(&p, "A_KEY", &new).await });
            let until = async |what: &str, done: &dyn Fn(RunState) -> bool| {
                for _ in 0..200 {
                    if done(w.e.store.product_by_id(id).await.unwrap().run_state) {
                        return;
                    }
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
                panic!("never: {what}");
            };
            until("it is closed", &|s| s != RunState::Running).await;
            // What the server does with a request whose connection is gone.
            request.abort();
            until("it is no longer noted as under repair", &|_| locked(&w.e.live).is_empty()).await;
            let given = fs::read_to_string(w.base.join("given")).await.unwrap_or_default();
            assert_eq!(given.lines().last().map(str::trim), Some(format!("given {value}").as_str()), "{given}");
            // Without an app that answers the start fails. Even so it is not left as if it starts.
            assert_ne!(w.e.store.product_by_id(id).await.unwrap().run_state, RunState::Starting);
        }
        let left: Vec<_> = std::fs::read_dir(w.e.config.data.join("secrets/products/club")).unwrap().map(|f| f.unwrap().file_name()).collect();
        assert_eq!(left, ["A_KEY"]);
    }

    #[tokio::test]
    #[ignore = "needs a database"]
    async fn tests_cover_open_and_the_product_s_address_lead_to_the_app_itself_no_copy_is_running_after_a_finished_change_and_its_checks_still_use_the_stand_in() {
        an_app_that_answers().await;
        let w = World::new("itself").await;
        let says = format!(r#"{{"schema":1,"mandalia":true,{RUN}"#);
        let own = w.product("own", "OWN", &says, true).await;
        let other = w.product("other", "OTH", &format!(r#"{{"schema":1,{RUN}"#), false).await;
        // Not watched: the watch would start it beside what is looked at.
        w.e.store.run_state(other.id, RunState::Stopped).await.unwrap();
        // The stand-in that was running before mandalia was updated.
        fs::write(w.base.join("up"), "t-app-own").await.unwrap();

        w.e.watch_products().await.unwrap();
        assert!(!w.calls().await.iter().any(|c| c.starts_with("run -d --name t-app-own")));
        assert!(!w.copy_is_up(), "the copy is closed");
        // What Open and the address go by.
        let card = w.card(own.id).await;
        assert_eq!((card.itself, card.product.run_state, card.version.as_deref(), card.later), (true, RunState::Running, Some(env!("CARGO_PKG_VERSION")), 0));
        assert_eq!(w.e.own_address(own.id).as_deref(), Some("http://localhost:7700/"));
        assert_eq!(w.e.address_of(&own, Some("mac.ts.net")), "https://mac.ts.net");
        assert_eq!((w.card(other.id).await.itself, w.e.own_address(other.id)), (false, None));

        // A finished change: the stand-in is tried, then stopped.
        w.calls().await;
        assert_eq!(w.e.release(&own, false).await.unwrap().outcome, Outcome::Ok);
        let calls = w.calls().await;
        let tried = calls.iter().position(|c| c.starts_with("run -d --name t-app-own") && c.ends_with("exec node stand-in.mjs")).expect("tried");
        assert!(calls[tried..].iter().any(|c| c == "rm -f t-app-own"), "{calls:?}");
        assert!(!w.copy_is_up());
        // Nothing starts it again, neither the watch nor a press of Start.
        w.e.watch_products().await.unwrap();
        w.e.start_product(&w.e.store.product_by_id(own.id).await.unwrap()).await.unwrap();
        let calls = w.calls().await;
        assert!(!w.copy_is_up() && !calls.iter().any(|c| c.starts_with("run -d")), "{} {calls:?}", w.copy_is_up());

        // Its checks still try the stand-in.
        let checked = |p: &Product| store::work::Start { product: p.id, plan: None, ticket: None, kind: StepKind::Check, model: None, fresh: false };
        let a = w.e.store.start(&checked(&own)).await.unwrap().unwrap();
        let commit = own.main_commit.clone().unwrap();
        // What the step is handed is written before it starts; how it ends does not matter here.
        let _ = w.e.check_commit(&a, &own, &commit, &[]).await;
        let plan = fs::read_to_string(w.e.run_dir(a.id).join("in/checks.json")).await.unwrap();
        assert!(plan.contains(r#""command":"node stand-in.mjs""#), "{plan}");

        // Only the product with mandalia's code may say it is mandalia, and only one.
        let claims = w.commit("other", "mandalia.json", &says, "Claim it").await;
        let a = w.e.store.start(&checked(&other)).await.unwrap().unwrap();
        let (done, _) = w.e.check_commit(&a, &other, &claims, &[]).await.unwrap();
        assert!(done.outcome == Outcome::Work && done.end.detail.unwrap().contains("Only the one product"));
        let second = w.product("second", "SEC", &says, true).await;
        assert!(!w.e.may_be_itself(&second).await.unwrap());
        assert!(w.e.may_be_itself(&own).await.unwrap());

        // The code and the short name alone do not make a product mandalia: its file has to say it.
        w.e.remove_product(&own).await.unwrap();
        w.e.remove_product(&second).await.unwrap();
        let by_name = w.product("mandalia", "MDL", &format!(r#"{{"schema":1,{RUN}"#), true).await;
        w.e.find_itself().await.unwrap();
        assert!(!w.card(by_name.id).await.itself);
        fs::remove_dir_all(&w.base).await.unwrap();
    }

    #[tokio::test]
    #[ignore = "needs a database"]
    async fn a_check_on_the_tree_the_product_runs_from_leaves_its_files() {
        let w = World::new("kept_tree").await;
        let p = w.product("shop", "SH", &format!(r#"{{"schema":1,{RUN}"#), false).await;
        let released = p.released_commit.clone().unwrap();
        let tree_of = async |commit: &str| w.e.tree_dir(&must(&w.e.repo("shop"), &["rev-parse", &format!("{commit}^{{tree}}")]).await.unwrap());
        let running = tree_of(&released).await;
        // Made when it was built, and in no commit. No result is kept for this tree.
        fs::write(running.join("built"), "pages").await.unwrap();
        // Looks at the running product's files while the checks run.
        let script = w.base.join("docker.sh");
        let look = format!("[ \"$1\" != run ] || cat {}/built >> {}/seen\n", running.display(), w.base.display());
        fs::write(&script, look + &fs::read_to_string(&script).await.unwrap()).await.unwrap();

        let check = async |commit: &str| {
            let start = store::work::Start { product: p.id, plan: None, ticket: None, kind: StepKind::Check, model: None, fresh: false };
            let a = w.e.store.start(&start).await.unwrap().unwrap();
            let asked = serde_json::from_value(serde_json::json!({ "text": "It works", "kind": "command", "run": "true" })).unwrap();
            let (done, _) = w.e.check_commit(&a, &p, commit, &[asked]).await.unwrap();
            assert_eq!(done.outcome, Outcome::Ok, "{:?}", done.end.detail);
            w.e.store.finish(a.id, done.outcome, &done.end).await.unwrap();
        };
        check(&released).await;
        // Seen at both phases, and there afterwards.
        assert_eq!(fs::read_to_string(w.base.join("seen")).await.unwrap(), "pagespages");
        assert_eq!(fs::read_to_string(running.join("built")).await.unwrap(), "pages");

        // A tree nothing runs from gets what its check built.
        let next = w.commit("shop", "app.js", "new", "A change").await;
        check(&next).await;
        assert!(tree_of(&next).await.join("app.js").exists());
        assert_eq!(fs::read_to_string(running.join("built")).await.unwrap(), "pages");
        fs::remove_dir_all(&w.base).await.unwrap();
    }

    #[tokio::test]
    #[ignore = "needs a database"]
    async fn a_failed_install_is_tried_again_and_not_answered_from_what_was_saved() {
        let w = World::new("failed_install").await;
        let p = w.product("shop", "SH", &format!(r#"{{"schema":1,{RUN}"#), false).await;
        let commit = w.commit("shop", "app.js", "new", "A change").await;
        // The phase named in "fails" ends with 1 and says why, as the step's script does.
        let (script, at) = (w.base.join("docker.sh"), w.base.display());
        let fails = format!(
            r#"case "$1 $2" in
'run -d') echo 0 > {at}/code; case "$*" in *"check.mjs $(cat {at}/fails)") echo 1 > {at}/code; for out in {at}/data/runs/*/out; do
  echo 'It did not work' > "$out/failure.txt"; echo "[{{\"name\":\"$(cat {at}/named)\",\"output\":\"\"}}]" > "$out/failures.json"; done ;; esac ;;
'container inspect') case "$*" in *mandalia.check*|*mandalia.keys*) ;; *) echo "false $(cat {at}/code) false"; exit ;; esac ;;
esac
"#
        );
        fs::write(&script, fails + &fs::read_to_string(&script).await.unwrap()).await.unwrap();
        // The phases that were started for one check of the same files.
        let check = async || {
            let start = store::work::Start { product: p.id, plan: None, ticket: None, kind: StepKind::Check, model: None, fresh: false };
            let a = w.e.store.start(&start).await.unwrap().unwrap();
            w.calls().await;
            let (done, failed) = w.e.check_commit(&a, &p, &commit, &[]).await.unwrap();
            assert_eq!((done.outcome, done.end.detail.as_deref().map(str::trim)), (Outcome::Work, Some("It did not work")));
            w.e.store.finish(a.id, done.outcome, &done.end).await.unwrap();
            let started = w.calls().await.into_iter().filter(|c| c.starts_with("run -d")).map(|c| c.rsplit(' ').next().unwrap().to_owned());
            (failed, started.collect::<Vec<_>>())
        };
        for (phase, named) in [("install", "install"), ("check", "check:t")] {
            fs::write(w.base.join("fails"), phase).await.unwrap();
            fs::write(w.base.join("named"), named).await.unwrap();
            let first = check().await;
            assert_eq!(first, (Some(named.to_owned()), if phase == "install" { vec!["install".to_owned()] } else { vec!["install".to_owned(), "check".to_owned()] }));
            // The packages are fetched anew, as the network may be another by now. What a check found
            // in the same files is kept, and nothing runs for it.
            let again = check().await;
            assert_eq!(again, if phase == "install" { first } else { (first.0, vec![]) });
        }
        fs::remove_dir_all(&w.base).await.unwrap();
    }

    #[tokio::test]
    #[ignore = "needs a database"]
    async fn generated_titles_name_the_change() {
        let w = World::new("titles").await;
        let manifest = |more: &str| format!(r#"{{"schema":1,{more}{RUN}"#);
        let shop = w.product("shop", "SH", &manifest(""), false).await;

        for failed in ["check:t", "install", "start"] {
            w.e.file_repair(&shop, shop.main_commit.as_deref().unwrap(), failed, &[]).await.unwrap();
        }
        for _ in 0..3 {
            w.e.store.crash(shop.id).await.unwrap();
        }
        w.e.revive(&shop, true).await.unwrap();

        let all = w.e.store.tickets(&store::tickets::Filter { product: Some("SH".into()), ..Default::default() }).await.unwrap();
        let mut titles: Vec<&str> = all.iter().map(|t| t.title.as_str()).collect();
        titles.sort_unstable();
        assert_eq!(
            titles,
            ["Fix shop crashing repeatedly", "Fix the package installation check after manual changes", "Fix the startup check after manual changes", "Fix the t check after manual changes",]
        );

        use crate::repeats::title;
        assert_eq!(title(Some(" lost input\non reload "), "SH-4"), "Add an automatic check for lost input on reload");
        for name in [None, Some("  "), Some("word ".repeat(30).as_str())] {
            assert_eq!(title(name, "SH-4"), "Add an automatic check for a repeated review finding (SH-4)");
        }
        let release = fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../release/auto.mjs")).await.unwrap();
        assert!(release.contains("const TICKET = 'Fix the failed release';"));
        fs::remove_dir_all(&w.base).await.unwrap();
    }

    #[tokio::test]
    #[ignore = "needs a database"]
    async fn a_version_of_mandalia_brings_only_what_was_merged_before_the_commit_that_made_it() {
        let w = World::new("comes_with").await;
        let p = w.product("mandalia", "MDL", &format!(r#"{{"schema":1,{RUN}"#), true).await;
        let before = w.commit("mandalia", "a", "a", "MDL-1: before").await;
        let planned = w.e.store.made_release(p.id, domain::versions::Number(0, 9, 0)).await.unwrap();
        let mut tickets = vec![];
        for title in ["before", "after"] {
            let new = serde_json::from_value(serde_json::json!({ "product": "MDL", "title": title })).unwrap();
            let id = w.e.store.add_ticket(&new, "person").await.unwrap();
            w.e.store.plan_into(id, w.e.store.ticket(id).await.unwrap().release_id, planned).await.unwrap();
            tickets.push(id);
        }
        w.e.store.merged(tickets[0], p.id, &before).await.unwrap();
        let versions = async || w.e.store.releases(p.id).await.unwrap().into_iter().map(|r| (r.name, r.released_at.is_some(), r.id)).collect::<Vec<_>>();

        // Installed, and the commit that made it has not arrived yet: nothing is said to be in use.
        w.e.finish_own(&p, "0.9.0").await.unwrap();
        assert!(versions().await.iter().all(|v| !v.1));

        w.commit("mandalia", "version", "0.9.0", "Version 0.9.0").await;
        let after = w.commit("mandalia", "b", "b", "MDL-2: after").await;
        w.e.store.merged(tickets[1], p.id, &after).await.unwrap();
        w.e.finish_own(&p, "0.9.0").await.unwrap();
        let all = versions().await;
        let of = async |ticket: i64| {
            let release = w.e.store.ticket(ticket).await.unwrap().release_id;
            all.iter().find(|v| Some(v.2) == release).map(|v| (v.0.clone(), v.1)).unwrap()
        };
        assert_eq!(of(tickets[0]).await, ("0.9.0".to_owned(), true));
        assert_eq!(of(tickets[1]).await, ("0.10.0".to_owned(), false));
        fs::remove_dir_all(&w.base).await.unwrap();
    }

    #[tokio::test]
    #[ignore = "needs a database"]
    async fn a_library_that_is_not_here_gets_its_update_ticket_and_the_page_names_it() {
        let w = World::new("outside_library").await;
        let at = "https://github.com/ww/petal/releases/download/v0.1.0/petal-0.1.0.tgz";
        fs::create_dir_all(w.work("shop")).await.unwrap();
        fs::write(w.work("shop").join("package.json"), format!(r#"{{"dependencies":{{"petal":"{at}"}}}}"#)).await.unwrap();
        let shop = w.product("shop", "SH", &format!(r#"{{"schema":1,{RUN}"#), false).await;
        // As the hourly look keeps what GitHub names.
        let newest = serde_json::json!({ "ww/petal": { "number": "0.2.0", "files": { "petal-0.2.0.tgz": "ab".repeat(32) } } });
        w.e.store.keep("package_newest", Some(&newest)).await.unwrap();
        w.e.update_libraries().await.unwrap();

        let filed = w.e.store.updates().await.unwrap();
        assert_eq!(filed.iter().map(|t| (t.title.as_str(), t.takes_tree.as_deref())).collect::<Vec<_>>(), [("Update petal to the latest version", Some("0.2.0"))]);
        let page = w.e.libraries_of("shop").await.unwrap();
        let used = &page.packages[0];
        assert_eq!((used.version.as_str(), used.newest.as_deref(), used.why.as_deref()), ("0.1.0", Some("0.2.0"), Some("the newest one is about to be put in")));
        assert_eq!(used.ticket.as_ref(), Some(&filed[0].key));
        let head = w.e.take_library(&filed[0], &w.e.store.product_by_id(shop.id).await.unwrap(), "petal").await.unwrap().unwrap();
        let package = must(&w.e.repo("shop"), &["show", &format!("{head}:package.json")]).await.unwrap();
        assert!(package.contains("/v0.2.0/petal-0.2.0.tgz"), "{package}");
        fs::remove_dir_all(&w.base).await.unwrap();
    }

    /// The sweep closes such a ticket, but the library can go back after it was last looked at.
    #[tokio::test]
    #[ignore = "needs a database"]
    async fn an_update_ticket_that_starts_does_not_take_a_version_the_person_refused() {
        let w = World::new("refused_at_start").await;
        let at = "https://github.com/ww/petal/releases/download/v0.1.0/petal-0.1.0.tgz";
        fs::create_dir_all(w.work("shop")).await.unwrap();
        fs::write(w.work("shop").join("package.json"), format!(r#"{{"dependencies":{{"petal":"{at}"}}}}"#)).await.unwrap();
        let shop = w.product("shop", "SH", &format!(r#"{{"schema":1,{RUN}"#), false).await;
        let newest = async |number: &str| {
            let named = serde_json::json!({ "ww/petal": { "number": number, "files": { format!("petal-{number}.tgz"): "ab".repeat(32) } } });
            w.e.store.keep("package_newest", Some(&named)).await.unwrap();
        };
        // The person drops the update to 0.2.0, and 0.3.0 gets a ticket.
        newest("0.2.0").await;
        w.e.update_libraries().await.unwrap();
        let refused = w.e.store.updates().await.unwrap()[0].id;
        w.e.store.set_status(refused, Status::Done, Some(domain::Resolution::Dropped), "person").await.unwrap();
        newest("0.3.0").await;
        w.e.update_libraries().await.unwrap();
        let open = w.e.store.updates().await.unwrap().into_iter().find(|t| t.id != refused).unwrap();

        // Back at 0.2.0, and the ticket starts before the next sweep.
        newest("0.2.0").await;
        assert_eq!(w.e.take_library(&open, &shop, "petal").await.unwrap(), None);
        let open = w.e.store.ticket(open.id).await.unwrap();
        assert_eq!((open.status, open.resolution), (Status::Done, Some(domain::Resolution::Dropped)));
        fs::remove_dir_all(&w.base).await.unwrap();
    }

    #[tokio::test]
    #[ignore = "needs a database"]
    async fn a_renamed_library_keeps_who_uses_it_and_its_publishing() {
        let w = World::new("renamed_library").await;
        let manifest = |more: &str| format!(r#"{{"schema":1,{more}{RUN}"#);
        let petal = w.product("petal", "PET", &manifest(r#""shares":"petal","#), false).await;
        w.commit("petal", "petal/design/drift.mjs", "", "A finder").await;
        w.commit("petal", "petal/package.json", r#"{"name":"petal"}"#, "A package").await;
        let finder = w.commit("petal", "petal/a.ts", "a", "A part").await;
        w.e.store.released(petal.id, &finder, false).await.unwrap();
        crate::libraries::keep_released(&w.e.repo("petal"), &finder).await.unwrap();
        fs::create_dir_all(w.work("shop").join("vendor/petal")).await.unwrap();
        fs::write(w.work("shop").join("vendor/petal/a.ts"), "a").await.unwrap();
        let shop = w.product("shop", "SH", &manifest(r#""libraries":["petal"],"#), false).await;
        w.e.store.rename_product(petal.id, "Bloom", Some("bloom")).await.unwrap();
        w.e.store.rename_product(shop.id, "Store", Some("store")).await.unwrap();
        w.e.watch_leftovers().await.unwrap();

        // Both pages, asked as the browser asks, by the name each has now.
        let page = w.e.libraries_of("bloom").await.unwrap();
        assert!(page.shares && page.package.is_some() && page.own.is_empty(), "{page:?}");
        assert_eq!(page.used_by.iter().map(|u| u.key.as_str()).collect::<Vec<_>>(), ["SH"]);
        assert_eq!(page.products.iter().map(|p| p.key.as_str()).collect::<Vec<_>>(), ["SH"]);
        let page = w.e.libraries_of("store").await.unwrap();
        assert_eq!((page.uses.len(), page.own.len()), (1, 1), "{page:?}");

        // Published: a product that still calls it by the old name may fetch the package.
        w.e.store.set_publishing(petal.id, Some(true), None, None).await.unwrap();
        sqlx::query("update products set github_name = 'me/petal' where id = $1").bind(petal.id).execute(&w.e.store.pool).await.unwrap();
        assert!(w.e.fetches_packages(0, shop.id, true).await.unwrap());
        fs::remove_dir_all(&w.base).await.unwrap();
    }

    #[tokio::test]
    #[ignore = "needs a database"]
    async fn the_check_lets_the_undo_of_a_move_to_the_package_bring_the_copy_back_and_no_other_ticket() {
        // The undone ticket took the copy out (the move), or replaced it by another (an old update).
        for (world, moves, refusal) in [("undone_move", true, "cannot be copied into a product"), ("undone_update", false, "is an old copy of")] {
            let w = World::new(world).await;
            let manifest = |more: &str| format!(r#"{{"schema":1,{more}{RUN}"#);
            fs::create_dir_all(w.work("shop").join("vendor/petal")).await.unwrap();
            fs::write(w.work("shop").join("vendor/petal/a.ts"), "a").await.unwrap();
            let shop = w.product("shop", "SH", &manifest(r#""libraries":["petal"],"#), false).await;
            let (s, work, repo) = (&w.e.store, w.work("shop"), w.e.repo("shop"));
            let new = |title: &str| store::tickets::NewTicket { product: "SH".into(), title: title.into(), ..Default::default() };
            let moving = s.add_ticket(&new("Update Petal"), "person").await.unwrap();
            must(&work, &["checkout", "-q", "-b", "move"]).await.unwrap();
            if moves {
                fs::remove_dir_all(work.join("vendor")).await.unwrap();
                fs::write(work.join("mandalia.json"), manifest("")).await.unwrap();
            } else {
                fs::write(work.join("vendor/petal/a.ts"), "b").await.unwrap();
            }
            must(&work, &["commit", "-q", "-a", "-m", "Move"]).await.unwrap();
            must(&work, &["checkout", "-q", "main"]).await.unwrap();
            must(&work, &["merge", "-q", "--no-ff", "-m", "merged", "move"]).await.unwrap();
            let merged = must(&work, &["rev-parse", "HEAD"]).await.unwrap();
            must(&repo, &["fetch", "-q", path(&work).unwrap(), "+HEAD:refs/heads/main"]).await.unwrap();
            s.merged(moving, shop.id, &merged).await.unwrap();

            // The person presses Undo, and the build step takes the merge back.
            let undo = s.add_undo(moving, "person").await.unwrap();
            must(&work, &["revert", "--no-edit", "-m", "1", &merged]).await.unwrap();
            let back = must(&work, &["rev-parse", "HEAD"]).await.unwrap();
            must(&repo, &["fetch", "-q", path(&work).unwrap(), "+HEAD:refs/heads/t/undo"]).await.unwrap();
            let other = s.add_ticket(&new("Copy Petal"), "person").await.unwrap();
            for (ticket, refused) in [(undo, false), (other, true)] {
                let start = store::work::Start { product: shop.id, plan: None, ticket: Some(ticket), kind: StepKind::Check, model: None, fresh: false };
                let a = s.start(&start).await.unwrap().unwrap();
                let (done, _) = w.e.check_commit(&a, &shop, &back, &[]).await.unwrap();
                assert_eq!(done.end.detail.as_deref().is_some_and(|d| d.contains(refusal)), refused, "{:?}", done.end.detail);
                assert_eq!(done.outcome == Outcome::Ok, !refused, "{:?}", done.end.detail);
                s.finish(a.id, done.outcome, &done.end).await.unwrap();
            }
            fs::remove_dir_all(&w.base).await.unwrap();
        }
    }

    /// The person's folder of a product, looked at again after a rename.
    async fn settled(w: &World, id: i64) -> Product {
        w.e.settle_folder(id).await.unwrap();
        w.e.store.product_by_id(id).await.unwrap()
    }

    #[tokio::test]
    #[ignore = "needs a database"]
    async fn tests_cover_a_rename_while_another_product_uses_it_while_a_ticket_is_being_built_onto_a_name_that_is_taken_and_stopped_half_way() {
        let w = World::new("renames").await;
        let manifest = |uses: &str| format!(r#"{{"schema":1,"uses":[{uses}],{RUN}"#);
        let used = w.product("rift-study", "RS", &manifest(""), false).await;
        let shop = w.product("shop", "SH", &manifest(r#""rift-study""#), false).await;
        let (s, id) = (&w.e.store, used.id);
        w.e.hand_over(&used).await.unwrap();
        let folder = |name: &str| w.base.join("products").join(name);

        // A ticket is being built.
        let new = serde_json::from_value(serde_json::json!({ "product": "RS", "title": "Build" })).unwrap();
        let ticket = s.ticket(s.add_ticket(&new, "person").await.unwrap()).await.unwrap();
        let start = "insert into attempts (product_id, ticket_id, kind) values ($1, $2, 'build') returning id";
        let attempt: i64 = sqlx::query_scalar(start).bind(id).bind(ticket.id).fetch_one(&s.pool).await.unwrap();
        let work = w.e.work(&used, &ticket);
        let (app, repo) = (w.e.app_name(&used), w.e.repo(used.home()));

        // Stopped while it is written down: nothing of it is.
        let sql = async |q: &'static str| sqlx::query(q).execute(&s.pool).await.unwrap();
        sql("create function stop() returns trigger language plpgsql as $$ begin raise 'stopped'; end $$").await;
        sql("create trigger stop before insert on old_slugs execute function stop()").await;
        assert!(s.rename_product(id, "Porophet", None).await.is_err());
        let p = s.product_by_id(id).await.unwrap();
        assert_eq!((p.name.as_str(), p.slug.as_str(), p.folder, p.folder_due), ("rift-study", "rift-study", None, false));
        sql("drop trigger stop on old_slugs").await;

        // What the person was not shown is not done.
        assert!(s.rename_product(id, "Porophet", Some("rift-study")).await.is_err());
        s.rename_product(id, "Porophet", Some("porophet")).await.unwrap();

        // The work goes on where it was, and so does the app.
        let p = s.product_by_id(id).await.unwrap();
        assert_eq!((w.e.work(&p, &ticket), w.e.app_name(&p), w.e.repo(p.home())), (work, app, repo));
        assert_eq!(s.attempt(attempt).await.unwrap().state, AttemptState::Running);

        // Stopped before the folder followed: the next look moves it.
        assert!(folder("rift-study").exists() && p.folder_due);
        w.e.hand_over(&p).await.unwrap();
        assert!(!folder("porophet").exists(), "no second folder beside the one still to be moved");
        let p = settled(&w, id).await;
        assert_eq!((p.folder, p.folder_due, folder("porophet").exists(), folder("rift-study").exists()), (None, false, true, false));
        // Stopped after the folder was moved and before that was written down.
        s.rename_product(id, "Porophet Two", None).await.unwrap();
        fs::rename(folder("porophet"), folder("porophet-two")).await.unwrap();
        let p = s.product_by_id(id).await.unwrap();
        assert_eq!(w.e.folder(&p).await, folder("porophet-two"));
        let p = settled(&w, id).await;
        assert_eq!((p.folder.as_deref(), p.folder_due), (None, false));

        // Another product uses it, by the old name or a new one.
        assert_eq!(w.e.users_of(&p).await.unwrap(), ["shop"]);
        for name in ["rift-study", "porophet", "porophet-two"] {
            assert_eq!(w.e.uses_refusal("shop", ProductKind::App, &[name.to_owned()]).await.unwrap(), None, "{name}");
            let mut spec = crate::docker::Spec::default();
            w.e.give_ways(&mut spec, &[name.to_owned()]).await.unwrap();
            for variable in ["RIFT_STUDY_URL", "POROPHET_URL", "POROPHET_TWO_URL"] {
                assert!(spec.env.iter().any(|(k, v)| k == variable && v.ends_with(&(20_000 + id).to_string())), "{name}: {variable} in {:?}", spec.env);
            }
            assert!(spec.labels.contains(&("uses".into(), id.to_string())));
        }
        let circle = w.e.uses_refusal("porophet", ProductKind::App, &["shop".to_owned()]).await.unwrap();
        assert!(circle.is_some_and(|c| c.contains("circle")));

        // A name that is taken, now or before: the name changes and the address stays.
        for name in ["Porophet Two", "Rift study"] {
            let shown = w.e.rename_preview(&s.product_by_id(shop.id).await.unwrap(), name).await.unwrap();
            assert_eq!((shown.address.as_str(), shown.taken.is_some()), ("shop", true), "{name}");
            s.rename_product(shop.id, name, Some("shop")).await.unwrap();
            let p = s.product_by_id(shop.id).await.unwrap();
            assert_eq!((p.name.as_str(), p.slug.as_str()), (name, "shop"));
        }
        assert!(s.adopt_product("AB", "rift-study", "Rift", "c0", true).await.is_err(), "an old short name is never another's");

        // Its own old one can be taken back.
        s.rename_product(id, "Rift study", Some("rift-study")).await.unwrap();
        let p = settled(&w, id).await;
        assert_eq!((p.slug.as_str(), p.home(), folder("rift-study").exists()), ("rift-study", "rift-study", true));
        assert_eq!(p.old_slugs, ["porophet", "porophet-two"]);

        // A folder with something open or changed keeps its name.
        for (file, name) in [("page.txt", "Changed"), (".page.txt.swp", "Open")] {
            fs::write(folder("rift-study").join(file), "mine").await.unwrap();
            let p = s.product_by_id(id).await.unwrap();
            assert_eq!(w.e.rename_preview(&p, name).await.unwrap().folder, Some(("rift-study".into(), false)), "{name}");
            s.rename_product(id, name, None).await.unwrap();
            let p = settled(&w, id).await;
            assert_eq!((p.folder.as_deref(), p.folder_due, folder("rift-study").join(file).exists()), (Some("rift-study"), false, true), "{name}");
            fs::remove_file(folder("rift-study").join(file)).await.unwrap();
        }
    }

    #[tokio::test]
    #[ignore = "needs a database"]
    async fn the_old_address_opens_the_same_page_at_the_new_one() {
        let w = World::new("moved").await;
        let before = w.product("riftbound-card-library-2", "RC", &format!(r#"{{"schema":1,{RUN}"#), false).await;
        for name in ["Porodex", "Porodex Cards"] {
            w.e.store.rename_product(before.id, name, None).await.unwrap();
        }
        for old in ["riftbound-card-library-2", "porodex"] {
            let p = w.e.store.product_by_slug(old).await.unwrap().unwrap();
            let to = w.e.moved_to(&p, old, "/cards/12?sort=name");
            assert_eq!((p.id, to.as_deref()), (before.id, Some("http://porodex-cards.localhost:7700/cards/12?sort=name")), "{old}");
        }
        let now = w.e.store.product_by_slug("porodex-cards").await.unwrap().unwrap();
        assert_eq!(w.e.moved_to(&now, "porodex-cards", "/cards/12"), None);
    }
}
