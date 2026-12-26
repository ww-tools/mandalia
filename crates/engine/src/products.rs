//! Products: their repository, the person's folder, and keeping them running.
use crate::docker::Spec;
use crate::git::{self, must};
use crate::manifest::{self, PORT};
use crate::steps::{Done, path};
use crate::{Engine, locked};
use anyhow::{Context, Result};
use domain::*;
use std::sync::Arc;
use std::time::Duration;
use store::Product;
use tokio::fs;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

impl Engine {
    pub fn app_name(&self, p: &Product) -> String {
        format!("{}-app-{}", self.config.name, p.slug)
    }

    /// The repository, started from the template, and the person's folder. Safe to repeat.
    pub(crate) async fn create_product(&self, p: &Product) -> Result<()> {
        let repo = self.repo(&p.slug);
        if git::rev(&repo, "main").await.ok().flatten().is_none() {
            let _ = fs::remove_dir_all(&repo).await;
            must(&self.config.data, &["init", "-q", "--bare", "-b", "main", path(&repo)?]).await?;
            let work = self.config.data.join("work").join(format!("{}-start", p.slug));
            let _ = fs::remove_dir_all(&work).await;
            must(&self.config.data, &["clone", "-q", path(&repo)?, path(&work)?]).await?;
            let from = format!("{}/.", path(&self.config.template)?);
            anyhow::ensure!(crate::run::run("cp", &["-r", &from, path(&work)?], Duration::from_secs(60)).await?.ok, "the template could not be copied");
            for f in ["index.html", "package.json", "package-lock.json", "README.md"] {
                let at = work.join(f);
                let text = fs::read_to_string(&at).await?;
                let name = if f.ends_with(".json") { p.slug.clone() } else { p.name.replace('<', "").replace('&', "and") };
                fs::write(&at, text.replace("PRODUCT_NAME", &name)).await?;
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
        if !plain(folder) || !(2..=5).contains(&key.len()) || !key.chars().all(|c| c.is_ascii_uppercase()) || name.trim().is_empty() {
            return store::refuse("bad_name", "Give the folder's name (a-z, 0-9 and -), a key of 2 to 5 capital letters and a name.");
        }
        let dir = self.config.products.join(folder);
        let Some(commit) = (if dir.join(".git").exists() { git::rev(&dir, "refs/heads/main").await? } else { None }) else {
            return store::refuse("no_project", format!("There is no Git project with a main branch in the products folder under the name {folder}."));
        };
        if let Err(why) = manifest::read(&must(&dir, &["show", "main:mandalia.json"]).await?) {
            return store::refuse("bad_manifest", format!("{why:#}"));
        }
        let repo = self.repo(folder);
        anyhow::ensure!(!repo.exists(), "a repository with this name is already there");
        must(&self.config.data, &["clone", "-q", "--bare", "--no-hardlinks", "--single-branch", "-b", "main", path(&dir)?, path(&repo)?]).await?;
        match self.store.adopt_product(key, folder, name.trim(), &commit).await {
            Ok(p) => Ok(p),
            Err(why) => {
                let _ = fs::remove_dir_all(&repo).await;
                Err(why)
            }
        }
    }

    fn folder(&self, p: &Product) -> std::path::PathBuf {
        self.config.products.join(&p.slug)
    }

    /// Brings the person's folder up to date, unless they have unsaved changes in it.
    pub(crate) async fn hand_over(&self, p: &Product) -> Result<()> {
        let (repo, dir) = (self.repo(&p.slug), self.folder(p));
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
        must(&dir, &["fetch", "-q", path(&repo)?, "main"]).await?;
        let o = git::git(&dir, &["merge", "-q", "--ff-only", "FETCH_HEAD"]).await?;
        self.store.folder_note(p.id, (!o.ok).then_some("This product's folder was changed in a way that does not fit the newest version, so that is not in it.")).await
    }

    /// Commits the person made in their folder become part of main.
    pub(crate) async fn take_in(&self, p: &Product) -> Result<()> {
        let (repo, dir) = (self.repo(&p.slug), self.folder(p));
        if !dir.join(".git").exists() {
            return Ok(());
        }
        let Some(theirs) = git::rev(&dir, "refs/heads/main").await? else { return Ok(()) };
        let ours = must(&repo, &["rev-parse", "main"]).await?;
        if theirs == ours || git::rev(&repo, &format!("{theirs}^{{commit}}")).await?.is_some() {
            return Ok(());
        }
        must(&repo, &["fetch", "-q", path(&dir)?, "main"]).await?;
        if git::is_ancestor(&repo, &ours, &theirs).await? {
            must(&repo, &["update-ref", "refs/heads/main", &theirs, &ours]).await?;
            self.store.main_commit(p.id, &theirs).await?;
            self.store.note(Some(p.id), None, "person", "product.changed_by_hand", serde_json::json!({ "commit": theirs })).await?;
        }
        Ok(())
    }

    // ---- running ---------------------------------------------------------------------------

    pub(crate) fn app_spec(&self, p: &Product, tree: &str, name: &str) -> Spec {
        Spec {
            name: name.into(),
            kind: "app",
            image: self.config.step_image.clone(),
            labels: vec![("product".into(), p.id.to_string()), ("tree".into(), tree.into())],
            network: None,
            mounts: vec![(format!("{}:trees/{tree}", self.volume("data")), "/app".into(), true), (self.volume(&format!("app-{}", p.slug)), "/data".into(), false)],
            env: vec![("HOME".into(), "/tmp".into()), ("PORT".into(), PORT.to_string()), ("DATA_DIR".into(), "/data".into())],
            cpus: "1",
            memory: "1g",
            workdir: "/app".into(),
            command: vec![],
        }
    }

    /// Starts the version at main in place of the one that runs.
    pub(crate) async fn release(self: &Arc<Self>, p: &Product) -> Result<Done> {
        let commit = p.main_commit.clone().context("nothing to release")?;
        match self.launch(p, &commit).await? {
            None => {
                self.store.released(p.id, &commit).await?;
                self.hand_over(p).await?;
                let m = self.manifest(p, &commit).await?;
                let timers: Vec<_> = m.schedules.into_iter().map(|t| (t.name, t.cron, t.timezone, t.command)).collect();
                self.store.sync_schedules(p.id, &timers).await?;
                if p.publish_auto && p.public_url.is_some() {
                    self.start_publishing(&self.store.product_by_id(p.id).await?);
                }
                self.tell("state", Some(p.id), None);
                Ok(Done::ok())
            }
            Some(why) => {
                if let Some(old) = &p.released_commit {
                    self.launch(p, old).await?;
                }
                Ok(Done::work("release", format!("The new version did not start.\n{why}")))
            }
        }
    }

    pub(crate) async fn manifest(&self, p: &Product, commit: &str) -> Result<manifest::Manifest> {
        manifest::read(&must(&self.repo(&p.slug), &["show", &format!("{commit}:mandalia.json")]).await?)
    }

    /// None when it runs and answers, otherwise what it said.
    async fn launch(&self, p: &Product, commit: &str) -> Result<Option<String>> {
        let tree = must(&self.repo(&p.slug), &["rev-parse", &format!("{commit}^{{tree}}")]).await?;
        anyhow::ensure!(self.tree_dir(&tree).exists(), "the built files of this version are gone");
        let m = self.manifest(p, commit).await?;
        let name = self.app_name(p);
        self.docker.remove(&name).await;
        let data = self.volume(&format!("app-{}", p.slug));
        self.docker.volume(&data).await?;
        let mount = format!("type=volume,src={data},dst=/data");
        let o = self.docker.helper("none", &mount, &self.config.step_image, &["chown", "1000:1000", "/data"], Duration::from_secs(60)).await?;
        anyhow::ensure!(o.ok, "{}", o.stderr);
        let engine = format!("{}-engine", self.config.name);
        if p.internet {
            // Made anew when the person allows or stops internet use.
            self.docker.network(&name, false, &[(&engine, "engine")]).await?;
        } else {
            self.docker.network(&name, true, &[(&engine, "engine")]).await?;
        }
        let mut s = self.app_spec(p, &tree, &name);
        s.image = m.tools.image(&self.config.step_image);
        s.network = Some(name.clone());
        s.command = vec!["sh".into(), "-c".into(), format!("exec {}", m.run.command)];
        self.docker.start(&s).await?;
        for _ in 0..60 {
            tokio::time::sleep(Duration::from_millis(500)).await;
            if self.healthy(p, &m.run.health).await {
                return Ok(None);
            }
            if self.docker.ended(&name).await?.is_some() {
                break;
            }
        }
        let said = self.docker.logs(&name, 60).await;
        self.docker.remove(&name).await;
        Ok(Some(if said.trim().is_empty() { "It did not answer within 30 seconds.".into() } else { said }))
    }

    async fn healthy(&self, p: &Product, at: &str) -> bool {
        let look = async {
            let mut c = tokio::net::TcpStream::connect((self.app_name(p), PORT)).await?;
            c.write_all(format!("GET {at} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n").as_bytes()).await?;
            let mut b = [0u8; 12];
            c.read_exact(&mut b).await?;
            std::io::Result::Ok(b.starts_with(b"HTTP/1.1 2"))
        };
        tokio::time::timeout(Duration::from_secs(3), look).await.is_ok_and(|r| r.unwrap_or(false))
    }

    pub async fn start_product(&self, p: &Product) -> Result<()> {
        let Some(commit) = &p.released_commit else { return store::refuse("not_built", "There is nothing to open yet. The first version is still being built.") };
        self.store.run_state(p.id, RunState::Starting).await?;
        self.tell("state", Some(p.id), None);
        let r = self.launch(p, commit).await?;
        self.store.run_state(p.id, if r.is_none() { RunState::Running } else { RunState::Broken }).await?;
        self.tell("state", Some(p.id), None);
        match r {
            None => Ok(()),
            Some(why) => store::refuse("did_not_start", format!("{} did not start. {}", p.name, crate::run::tail(&why, 300))),
        }
    }

    pub async fn stop_product(&self, p: &Product) -> Result<()> {
        self.store.run_state(p.id, RunState::Stopped).await?;
        self.docker.remove(&self.app_name(p)).await;
        self.tell("state", Some(p.id), None);
        Ok(())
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
        let name = self.app_name(p);
        self.docker.remove(&name).await;
        self.docker.drop_network(&name, &[&format!("{}-engine", self.config.name)]).await;
        // The repository and saved data are kept beside the backups, in case this was a mistake.
        let kept = self.config.data.join("backups").join("removed");
        fs::create_dir_all(&kept).await?;
        let _ = fs::rename(self.repo(&p.slug), kept.join(format!("{}-{}.git", p.slug, p.id))).await;
        let _ = fs::remove_dir_all(self.config.data.join("work").join(&p.slug)).await;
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
        Ok(())
    }

    /// Starts what should run and does not. Too many crashes in an hour stop that and file a bug.
    pub(crate) async fn watch_products(self: &Arc<Self>) -> Result<()> {
        let seen = self.docker.list("app").await?;
        let busy: std::collections::HashSet<i64> = self.store.running().await?.iter().filter(|a| a.kind == StepKind::Release).map(|a| a.product_id).collect();
        for c in self.store.products().await? {
            let p = c.product;
            let name = self.app_name(&p);
            let up = seen.iter().any(|s| s.name == name && s.running);
            // Attempt ids are positive, so a product under repair is noted as a negative one.
            if p.run_state != RunState::Running || up || busy.contains(&p.id) || !locked(&self.live).insert(-p.id) {
                continue;
            }
            let e = self.clone();
            tokio::spawn(async move {
                if let Err(why) = e.revive(&p, seen_dead(&name, &e).await).await {
                    eprintln!("{}: {why:#}", p.name);
                }
                locked(&e.live).remove(&-p.id);
            });
        }
        Ok(())
    }

    async fn revive(&self, p: &Product, crashed: bool) -> Result<()> {
        if crashed {
            let said = self.docker.logs(&self.app_name(p), 60).await;
            if self.store.crash(p.id).await? > 3 {
                self.store.run_state(p.id, RunState::Broken).await?;
                self.docker.remove(&self.app_name(p)).await;
                self.store
                    .add_ticket(
                        &store::tickets::NewTicket {
                            product: p.key.clone(),
                            title: format!("{} keeps stopping", p.name),
                            body: Some(format!("It stopped more than three times within an hour. Its last words:\n\n{said}")),
                            kind: Some(TicketType::Bug),
                            priority: Some(Priority::Highest),
                            assignee: None,
                            status: Some(Status::Todo),
                            estimate: Some(3),
                            milestone_id: None,
                            parent: None,
                            labels: None,
                            criteria: None,
                            depends_on: None,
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

/// After a restart of the computer the container is simply gone or stopped; that is no crash.
async fn seen_dead(name: &str, e: &Engine) -> bool {
    matches!(e.docker.ended(name).await, Ok(Some((code, _))) if code != 0 && code != 137 && code != 143 && code != 255)
}
