//! Updating mandalia itself. The newest release is fetched in a helper container, taken only when it
//! is signed with our key, and put in place by a second helper that outlives the engine.
use crate::run::{Out, run, tail};
use crate::steps::path;
use crate::{Config, Engine, locked};
use anyhow::{Context, Result, bail, ensure};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::fs;

const FETCH: &str = include_str!("update/fetch.mjs");
/// Made by `node release/sign.mjs key`. Without one in the build, updating is off.
const KEY: &str = include_str!("../release-key.pub");
const PRESENT: &str = env!("CARGO_PKG_VERSION");
const WAIT: Duration = Duration::from_secs(60);

/// Where releases lie and whose signature they need.
#[derive(Clone, Debug)]
pub struct Source {
    base: String,
    key: String,
    /// Plain http, for tests.
    insecure: bool,
}

fn source(config: &Config) -> Option<Source> {
    let set = |name: &str| std::env::var(name).ok().map(|v| v.trim().to_owned()).filter(|v| !v.is_empty());
    let mut base = set("MANDALIA_RELEASES")?;
    if !base.ends_with('/') {
        base.push('/');
    }
    let test_key = config.scripted.then(|| set("MANDALIA_RELEASE_KEY")).flatten();
    let key = test_key.unwrap_or_else(|| KEY.trim().to_owned());
    (!key.is_empty()).then_some(Source { base, key, insecure: config.scripted })
}

#[derive(Clone, Debug, Deserialize)]
pub struct Release {
    version: String,
    #[serde(default)]
    notes: String,
    gigabytes: f64,
    engine: String,
    step: String,
    db: String,
    engine_sha256: String,
    step_sha256: String,
    db_sha256: String,
    compose_sha256: String,
}

impl Release {
    /// Signed or not, nothing from outside may add a line to `.env` or a word to a command.
    fn read(text: &str) -> Result<Release> {
        let r: Release = serde_json::from_str(text).context("The newest release could not be read")?;
        let plain = |s: &str| !s.is_empty() && !s.starts_with('-') && s.chars().all(|c| c.is_ascii_alphanumeric() || "._-/:".contains(c));
        let sums = [&r.engine_sha256, &r.step_sha256, &r.db_sha256, &r.compose_sha256];
        ensure!(numbers(&r.version).is_some() && [&r.engine, &r.step, &r.db].into_iter().all(|i| plain(i)), "The newest release could not be read.");
        ensure!(sums.into_iter().all(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())), "The newest release could not be read.");
        Ok(r)
    }

    fn parts(&self) -> [(&str, &'static str, &str); 3] {
        [(&self.engine, "engine.tar.gz", &self.engine_sha256), (&self.step, "step.tar.gz", &self.step_sha256), (&self.db, "db.tar.gz", &self.db_sha256)]
    }
}

fn numbers(version: &str) -> Option<[u64; 3]> {
    let mut n = version.split('.').map(|p| p.parse().ok());
    let three = [n.next()??, n.next()??, n.next()??];
    n.next().is_none().then_some(three)
}

/// Compared as numbers: 0.10.0 is newer than 0.9.0.
pub fn newer(version: &str, than: &str) -> bool {
    matches!((numbers(version), numbers(than)), (Some(a), Some(b)) if a > b)
}

fn fetch_args(from: &Source, mode: &str, folder: &str, parts: &[String]) -> Vec<String> {
    let insecure = if from.insecure { "1" } else { "0" };
    let mut a: Vec<String> = ["node", "--input-type=module", "-e", FETCH, "--", mode, &from.base, &from.key, insecure, folder].map(String::from).to_vec();
    a.extend(parts.iter().cloned());
    a
}

/// What the fetch said, in words for the person.
fn fetched(o: Out) -> Result<String> {
    match o.code {
        Some(0) => Ok(o.stdout),
        Some(3) => bail!("The newest release is not signed by mandalia or is damaged, so it is not used. {}", o.stderr.trim()),
        Some(_) | None => bail!("The place with new versions could not be reached. Try again later."),
    }
}

/// What `GET /update` says. `latest` is never older than `current`.
#[derive(Debug, Serialize)]
pub struct News {
    current: &'static str,
    latest: Option<String>,
    notes: String,
    trouble: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Updating {
    pub state: String,
    pub version: String,
    pub since: DateTime<Utc>,
    pub backup: Option<String>,
    pub message: Option<String>,
}

impl Updating {
    fn goes_on(&self) -> bool {
        !matches!(self.state.as_str(), "done" | "failed")
    }
}

#[derive(Default)]
pub struct Updates(Mutex<Option<Updating>>);

impl Updates {
    pub fn now(&self) -> Option<Updating> {
        locked(&self.0).clone()
    }
}

/// What the helper leaves in the data volume for the engine that starts after it.
#[derive(Serialize, Deserialize)]
struct Ended {
    version: String,
    ok: bool,
    message: Option<String>,
    backup: String,
}

impl From<Ended> for Updating {
    fn from(e: Ended) -> Self {
        let state = if e.ok { "done" } else { "failed" };
        Updating { state: state.into(), version: e.version, since: Utc::now(), backup: Some(e.backup), message: e.message }
    }
}

async fn read_json<T: for<'a> Deserialize<'a>>(file: &Path) -> Option<T> {
    serde_json::from_slice(&fs::read(file).await.ok()?).ok()
}

impl Engine {
    async fn fetch(&self, from: &Source, mode: &str, parts: &[String]) -> Result<String> {
        let folder = self.config.data.join("update");
        fs::create_dir_all(&folder).await?;
        let args = fetch_args(from, mode, "/update", parts);
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let mount = format!("type=volume,src={},dst=/update,volume-subpath=update", self.volume("data"));
        // A test serves its releases on the installation's own network.
        let network = if self.config.scripted { format!("{}-core", self.config.name) } else { "bridge".into() };
        let limit = Duration::from_secs(if mode == "look" { 90 } else { 7200 });
        fetched(self.docker.helper(&network, &mount, &self.config.step_image, &args, limit).await?)
    }

    async fn newest(&self, from: &Source) -> Result<Release> {
        Release::read(&self.fetch(from, "look", &[]).await?)
    }

    /// Asks the release address, only when the person does.
    pub async fn look(&self) -> News {
        let mut news = News { current: PRESENT, latest: None, notes: String::new(), trouble: None };
        let Some(from) = source(&self.config) else { return news };
        match self.newest(&from).await {
            Ok(r) if newer(&r.version, PRESENT) => (news.latest, news.notes) = (Some(r.version), r.notes),
            Ok(_) => news.latest = Some(PRESENT.into()),
            Err(why) => news.trouble = Some(why.to_string()),
        }
        news
    }

    /// The person pressed Install. Refuses at once, or goes on by itself.
    pub async fn start_update(self: &Arc<Self>) -> Result<()> {
        let Some(from) = source(&self.config) else { return store::refuse("off", "This mandalia cannot update itself.") };
        let preparing = Updating { state: "downloading".into(), version: String::new(), since: Utc::now(), backup: None, message: None };
        let before = {
            let mut now = locked(&self.updates.0);
            if now.as_ref().is_some_and(Updating::goes_on) {
                return store::refuse("busy", "An update is running already.");
            }
            now.replace(preparing)
        };
        match self.may_update(&from).await {
            Ok((release, place)) => {
                self.update_step("downloading", &release.version, None);
                let e = self.clone();
                tokio::spawn(async move {
                    if let Err(why) = e.update(&from, &release, &place).await {
                        // Not there is as good as removed.
                        let _ = fs::remove_file(e.config.data.join("update/pending.json")).await;
                        let backup = e.updates.now().and_then(|u| u.backup);
                        e.update_step("failed", &release.version, backup);
                        if let Some(u) = locked(&e.updates.0).as_mut() {
                            u.message = Some(format!("Nothing was changed. {}", tail(&format!("{why:#}"), 600)));
                        }
                        e.tell("state", None, None);
                    }
                });
                Ok(())
            }
            Err(why) => {
                *locked(&self.updates.0) = before;
                Err(why)
            }
        }
    }

    async fn may_update(&self, from: &Source) -> Result<(Release, Place)> {
        let release = match self.newest(from).await {
            Ok(r) => r,
            Err(why) => return store::refuse("no_release", why.to_string()),
        };
        if !newer(&release.version, PRESENT) {
            return store::refuse("nothing_newer", "There is no newer version.");
        }
        let Some(place) = self.place().await? else {
            return store::refuse("not_installed", "This mandalia was not set up by its installer, so it cannot replace itself.");
        };
        // The download, what Docker makes of it, and the backup.
        let needed = (release.gigabytes * 4.0).ceil() as u64 + 2;
        let free = run("df", &["-Pk", path(&self.config.data)?], WAIT).await?;
        let free = free_gigabytes(&free.stdout).context("The free space could not be seen")?;
        if free < needed {
            return store::refuse("no_space", format!("The update needs {needed} GB of free space. There is {free} GB."));
        }
        Ok((release, place))
    }

    /// The image this engine runs on and the folder of the installation on the person's computer.
    async fn place(&self) -> Result<Option<Place>> {
        let format = r#"{{.Config.Image}}|{{index .Config.Labels "mandalia.folder"}}|{{index .Config.Labels "com.docker.compose.project.working_dir"}}"#;
        let o = self.docker.call(&["container", "inspect", &format!("{}-engine", self.config.name), "--format", format], WAIT).await?;
        Ok(o.ok.then(|| Place::read(o.stdout.trim())).flatten())
    }

    fn update_step(&self, state: &str, version: &str, backup: Option<String>) {
        let mut now = locked(&self.updates.0);
        let since = now.as_ref().filter(|u| u.state == state).map_or_else(Utc::now, |u| u.since);
        *now = Some(Updating { state: state.into(), version: version.into(), since, backup, message: None });
        drop(now);
        self.tell("state", None, None);
    }

    async fn update(self: &Arc<Self>, from: &Source, release: &Release, place: &Place) -> Result<()> {
        let folder = self.config.data.join("update");
        let _ = fs::remove_dir_all(&folder).await;
        let mut wanted = vec![format!("compose.yaml:{}", release.compose_sha256)];
        let mut load = vec![];
        for (image, file, sha256) in release.parts() {
            if !self.docker.call(&["image", "inspect", image, "--format", "x"], WAIT).await?.ok {
                wanted.push(format!("{file}:{sha256}"));
                load.push(file);
            }
        }
        self.fetch(from, "get", &wanted).await?;
        for file in load {
            let file = folder.join(file);
            let o = self.docker.call(&["load", "-q", "-i", path(&file)?], Duration::from_secs(1800)).await?;
            ensure!(o.ok, "Docker could not load the new version: {}", o.stderr.trim());
            fs::remove_file(file).await?;
        }
        self.update_step("backing_up", &release.version, None);
        let backup = self.back_up().await.context("No backup could be made")?;
        self.update_step("installing", &release.version, Some(backup.clone()));
        let pending = self.updates.now().context("the update is gone")?;
        fs::write(folder.join("pending.json"), serde_json::to_vec(&pending)?).await?;
        let helper = format!("{}-update", self.config.name);
        self.docker.remove(&helper).await;
        let args = helper_args(&self.config.name, &self.volume("data"), place, release, &backup);
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let o = self.docker.call(&args, WAIT).await?;
        ensure!(o.ok, "The update could not be started: {}", o.stderr.trim());
        self.follow_update();
        Ok(())
    }

    /// After a start: how the last update ended, or that one is still going on.
    pub async fn resume_update(self: &Arc<Self>) {
        let folder = self.config.data.join("update");
        if let Some(ended) = read_json::<Ended>(&folder.join("result.json")).await {
            *locked(&self.updates.0) = Some(ended.into());
        } else if let Some(pending) = read_json::<Updating>(&folder.join("pending.json")).await {
            *locked(&self.updates.0) = Some(pending);
            self.follow_update();
        }
    }

    /// Waits for the helper to say how it went.
    fn follow_update(self: &Arc<Self>) {
        let e = self.clone();
        tokio::spawn(async move {
            let result = e.config.data.join("update/result.json");
            let helper = format!("{}-update", e.config.name);
            let mut gone = 0;
            while gone < 3 {
                tokio::time::sleep(Duration::from_secs(1)).await;
                if let Some(ended) = read_json::<Ended>(&result).await {
                    *locked(&e.updates.0) = Some(ended.into());
                    e.tell("state", None, None);
                    return;
                }
                gone = if e.docker.running(&helper).await.unwrap_or(true) { 0 } else { gone + 1 };
            }
            if let Some(u) = locked(&e.updates.0).as_mut() {
                u.state = "failed".into();
                u.message = Some("The update did not finish. Run the installer of the newest version.".into());
            }
            e.tell("state", None, None);
        });
    }

    /// Puts away the line about a finished or failed update.
    pub async fn dismiss_update(&self) {
        if self.updates.now().is_some_and(|u| u.goes_on()) {
            return;
        }
        *locked(&self.updates.0) = None;
        for file in ["result.json", "pending.json"] {
            // Not there is as good as removed.
            let _ = fs::remove_file(self.config.data.join("update").join(file)).await;
        }
        self.tell("state", None, None);
    }
}

fn free_gigabytes(df: &str) -> Option<u64> {
    Some(df.lines().nth(1)?.split_whitespace().nth(3)?.parse::<u64>().ok()? / 1_048_576)
}

#[derive(Debug, PartialEq)]
struct Place {
    image: String,
    folder: String,
}

impl Place {
    /// `image|folder mandalia remembered|folder Compose saw`
    fn read(line: &str) -> Option<Place> {
        let mut w = line.split('|');
        let (image, ours, composes) = (w.next()?, w.next()?, w.next()?);
        let folder = if ours.is_empty() { composes } else { ours };
        // A comma would end the folder's name in `--mount`.
        (!image.is_empty() && !folder.is_empty() && !folder.contains(',')).then(|| Place { image: image.into(), folder: folder.into() })
    }
}

/// The helper that outlives the engine: the engine's present image, with the installation's folder.
fn helper_args(name: &str, data: &str, place: &Place, release: &Release, backup: &str) -> Vec<String> {
    let mut a: Vec<String> = ["run", "-d", "--rm", "--network", "none", "--user", "0", "--entrypoint", "mandalia"].map(String::from).to_vec();
    a.extend(["--name".into(), format!("{name}-update"), "--label".into(), format!("mandalia.name={name}"), "--label".into(), "mandalia.kind=update".into()]);
    a.extend(["-e".into(), format!("MANDALIA_NAME={name}"), "-e".into(), format!("MANDALIA_FOLDER={}", place.folder)]);
    a.extend(["--mount".into(), format!("type=bind,src={},dst=/install", place.folder)]);
    a.extend(["--mount".into(), format!("type=volume,src={data},dst=/data")]);
    a.extend(["--mount".into(), "type=bind,src=/var/run/docker.sock,dst=/var/run/docker.sock".into()]);
    a.push(place.image.clone());
    a.extend(["apply-update", &release.version, &release.engine, &release.step, &release.db, backup].map(String::from));
    a
}

// ---- in the helper -------------------------------------------------------------------------

struct Images<'a> {
    engine: &'a str,
    step: &'a str,
    db: &'a str,
}

/// `.env` with the three image lines changed and every other byte as it was.
fn with_images(env: &str, images: &Images) -> Result<String> {
    let new = [("ENGINE_IMAGE=", images.engine), ("STEP_IMAGE=", images.step), ("DB_IMAGE=", images.db)];
    let mut changed = 0;
    let text = env
        .split_inclusive('\n')
        .map(|line| {
            let end = &line[line.trim_end_matches(['\r', '\n']).len()..];
            match new.iter().find(|(key, _)| line.starts_with(key)) {
                Some((key, image)) => {
                    changed += 1;
                    format!("{key}{image}{end}")
                }
                None => line.to_owned(),
            }
        })
        .collect();
    ensure!(changed == new.len(), "The settings of the installation are not as the installer writes them.");
    Ok(text)
}

/// Puts the new version in place and starts it; when it does not answer, the one before comes back.
/// `start` starts what the folder says and waits for an answer from the engine of that image.
async fn replace(folder: &Path, new_compose: &Path, images: &Images<'_>, start: impl AsyncFn(&str) -> Result<(), &'static str>) -> Result<(), Failed> {
    let (env, compose) = (folder.join(".env"), folder.join("compose.yaml"));
    let (env_before, compose_before) = (folder.join(".env.before"), folder.join("compose.yaml.before"));
    let unchanged = |_| Failed::Unchanged;
    let old = fs::read_to_string(&env).await.map_err(unchanged)?;
    let old_image = old.lines().find_map(|l| l.strip_prefix("ENGINE_IMAGE=")).map(str::to_owned).ok_or(Failed::Unchanged)?;
    let new = with_images(&old, images).map_err(|_| Failed::Unchanged)?;
    // A copy keeps who may read it: the file holds the password.
    fs::copy(&env, &env_before).await.map_err(unchanged)?;
    fs::copy(&compose, &compose_before).await.map_err(unchanged)?;
    let put = async {
        fs::write(&env, new).await?;
        fs::copy(new_compose, &compose).await
    };
    let why = match put.await {
        Ok(_) => match start(images.engine).await {
            Ok(()) => return Ok(()),
            Err(why) => why,
        },
        Err(_) => "Its files could not be written.",
    };
    let back = async {
        fs::copy(&env_before, &env).await?;
        fs::copy(&compose_before, &compose).await
    };
    if back.await.is_ok() && start(&old_image).await.is_ok() { Err(Failed::PutBack(why)) } else { Err(Failed::Neither(why)) }
}

#[derive(Debug, PartialEq)]
enum Failed {
    Unchanged,
    PutBack(&'static str),
    Neither(&'static str),
}

fn ended(version: &str, backup: &str, done: Result<(), Failed>) -> Ended {
    let message = match done {
        Ok(()) => None,
        Err(Failed::Unchanged) => Some("The settings of the installation could not be read, so nothing was changed. Run the installer of the new version.".into()),
        Err(Failed::PutBack(why)) => Some(format!("Version {version} did not start, so the one before was put back. {why} Nothing was lost.")),
        Err(Failed::Neither(why)) => Some(format!(
            "Version {version} did not start, and the one before did not start again, perhaps because the new one had already changed your data. {why} Your data is in the backup {backup}."
        )),
    };
    Ended { version: version.into(), ok: message.is_none(), message, backup: backup.into() }
}

/// Docker Compose here reads a folder of Windows as one inside this container unless it knows it.
fn misread(config: &str) -> bool {
    config.split("/install/").skip(1).any(|r| r.as_bytes().get(1) == Some(&b':'))
}

/// Runs what the folder says. What Compose prints is never shown: it can hold the password.
async fn compose_up(name: &str, image: &str) -> Result<(), &'static str> {
    let compose = async |what: &[&str]| {
        let mut a = vec!["compose", "-f", "/install/compose.yaml", "--env-file", "/install/.env"];
        a.extend(what);
        run("docker", &a, Duration::from_secs(300)).await.ok().filter(|o| o.ok)
    };
    const REFUSED: &str = "Docker could not start it.";
    let config = compose(&["config"]).await.ok_or(REFUSED)?;
    if misread(&config.stdout) {
        return Err("Docker did not understand where your products folder is.");
    }
    compose(&["up", "-d"]).await.ok_or(REFUSED)?;
    let (engine, until) = (format!("{name}-engine"), Instant::now() + WAIT);
    while Instant::now() < until {
        let runs = run("docker", &["container", "inspect", &engine, "--format", "{{.Config.Image}}"], WAIT).await;
        let answers = run("docker", &["exec", &engine, "mandalia", "status"], Duration::from_secs(10)).await;
        if runs.is_ok_and(|o| o.stdout.trim() == image) && answers.is_ok_and(|o| o.ok) {
            return Ok(());
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    Err("It did not answer within a minute.")
}

/// `mandalia apply-update VERSION ENGINE STEP DB BACKUP`, in the helper container.
pub async fn apply(args: &[String]) -> Result<()> {
    let [version, engine, step, db, backup] = args else { bail!("This is run by mandalia itself, during an update.") };
    let name = std::env::var("MANDALIA_NAME").context("MANDALIA_NAME is not set")?;
    let images = Images { engine, step, db };
    let done = replace(Path::new("/install"), Path::new("/data/update/compose.yaml"), &images, async |image: &str| compose_up(&name, image).await).await;
    let ended = ended(version, backup, done);
    // Where it can be read even when no engine starts.
    if let Some(message) = &ended.message {
        let _ = fs::write("/install/update-failed.txt", format!("{message}\n")).await;
    }
    fs::write("/data/update/result.json", serde_json::to_vec(&ended)?).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    fn folder(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("mandalia-update-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn a_newer_version_is_told_by_its_numbers() {
        for (version, than) in [("0.10.0", "0.9.0"), ("1.0.0", "0.99.99"), ("0.9.10", "0.9.9")] {
            assert!(newer(version, than), "{version} over {than}");
            assert!(!newer(than, version), "{than} is older than {version}");
        }
        for version in ["0.9.0", "0.8.9", "1.0", "1.0.0.1", "1.0.x", "", "v2.0.0"] {
            assert!(!newer(version, "0.9.0"), "{version}");
        }
    }

    /// Serves the files of one folder over plain http, as long as the test runs.
    async fn serve(at: PathBuf) -> String {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}/", l.local_addr().unwrap());
        tokio::spawn(async move {
            while let Ok((mut s, _)) = l.accept().await {
                let mut ask = [0u8; 4096];
                let n = s.read(&mut ask).await.unwrap_or(0);
                let name = String::from_utf8_lossy(&ask[..n]).split_whitespace().nth(1).unwrap_or("/").trim_start_matches('/').to_owned();
                let (status, body) = match std::fs::read(at.join(name)) {
                    Ok(body) => ("200 OK", body),
                    Err(_) => ("404 Not Found", vec![]),
                };
                let head = format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                let _ = s.write_all(head.as_bytes()).await;
                let _ = s.write_all(&body).await;
            }
        });
        address
    }

    async fn node(script: &str, args: &[&str]) -> String {
        let mut a = vec!["--input-type=module", "-e", script, "--"];
        a.extend(args);
        let o = run("node", &a, WAIT).await.unwrap();
        assert!(o.ok, "{}", o.stderr);
        o.stdout
    }

    async fn fetch(from: &Source, mode: &str, to: &Path, parts: &[String]) -> Result<String> {
        let args = fetch_args(from, mode, to.to_str().unwrap(), parts);
        let args: Vec<&str> = args[1..].iter().map(String::as_str).collect();
        fetched(run("node", &args, WAIT).await.unwrap())
    }

    #[tokio::test]
    async fn a_release_that_is_not_ours_is_refused() {
        let (served, got) = (folder("served"), folder("got"));
        const SIGN: &str = r#"
            import { createHash, generateKeyPairSync, sign } from "node:crypto";
            import { readFileSync, writeFileSync } from "node:fs";
            const [dir] = process.argv.slice(1);
            const sum = createHash("sha256").update(readFileSync(`${dir}/engine.tar.gz`)).digest("hex");
            const release = JSON.stringify({ version: "9.0.0", sum });
            const { publicKey, privateKey } = generateKeyPairSync("ed25519");
            writeFileSync(`${dir}/release.json`, release);
            writeFileSync(`${dir}/release.json.sig`, sign(null, Buffer.from(release), privateKey).toString("base64"));
            process.stdout.write(`${publicKey.export({ format: "der", type: "spki" }).toString("base64")} ${sum}`);
        "#;
        std::fs::write(served.join("engine.tar.gz"), "the program").unwrap();
        let base = serve(served.clone()).await;
        let served_path = served.to_str().unwrap();
        let ours = node(SIGN, &[served_path]).await;
        let (key, sum) = ours.split_once(' ').unwrap();
        let from = Source { base, key: key.into(), insecure: true };
        let release = std::fs::read_to_string(served.join("release.json")).unwrap();
        let signature = std::fs::read_to_string(served.join("release.json.sig")).unwrap();
        let part = [format!("engine.tar.gz:{sum}")];
        let refused = |r: Result<String>| r.unwrap_err().to_string().contains("not signed by mandalia or is damaged");

        assert_eq!(fetch(&from, "look", &got, &[]).await.unwrap(), release);
        fetch(&from, "get", &got, &part).await.unwrap();
        assert_eq!(std::fs::read_to_string(got.join("engine.tar.gz")).unwrap(), "the program");
        std::fs::remove_file(got.join("engine.tar.gz")).unwrap();

        std::fs::write(served.join("release.json"), release.replace("9.0.0", "9.0.1")).unwrap();
        assert!(refused(fetch(&from, "look", &got, &[]).await), "changed after signing");
        std::fs::write(served.join("release.json"), &release).unwrap();
        std::fs::remove_file(served.join("release.json.sig")).unwrap();
        assert!(refused(fetch(&from, "look", &got, &[]).await), "unsigned");
        std::fs::write(served.join("release.json.sig"), &signature).unwrap();
        node(SIGN, &[served_path]).await;
        assert!(refused(fetch(&from, "look", &got, &[]).await), "signed by someone else");

        std::fs::write(served.join("engine.tar.gz"), "another program").unwrap();
        assert!(refused(fetch(&from, "get", &got, &part).await), "damaged");
        assert_eq!(std::fs::read_dir(&got).unwrap().count(), 0, "nothing of it is kept");

        let safe = Source { insecure: false, ..from };
        assert!(refused(fetch(&safe, "look", &got, &[]).await), "plain http");
    }

    const BEFORE: &str = "NAME=mandalia\r\nPORT=7701\r\nPRODUCTS=C:/Users/A B/mandalia\r\nDB_PASSWORD=s3cret\r\nENGINE_IMAGE=mandalia/engine:1.0.0\r\nSTEP_IMAGE=mandalia/step:1.0.0\r\nDB_IMAGE=postgres:18\r\nRELEASES=https://example.invalid/\r\n";
    const NEW: Images = Images { engine: "mandalia/engine:2.0.0", step: "mandalia/step:2.0.0", db: "postgres:19" };

    fn installed(name: &str) -> (PathBuf, PathBuf) {
        let d = folder(name);
        std::fs::write(d.join(".env"), BEFORE).unwrap();
        std::fs::write(d.join("compose.yaml"), "old").unwrap();
        std::fs::write(d.join("new.yaml"), "new").unwrap();
        (d.clone(), d.join("new.yaml"))
    }
    fn read(d: &Path, file: &str) -> String {
        std::fs::read_to_string(d.join(file)).unwrap()
    }

    #[tokio::test]
    async fn an_update_keeps_what_was_chosen() {
        let (d, compose) = installed("keeps");
        replace(&d, &compose, &NEW, async |_: &str| Ok(())).await.unwrap();
        assert_eq!(read(&d, ".env"), BEFORE.replace(":1.0.0", ":2.0.0").replace("postgres:18", "postgres:19"));
        assert_eq!([read(&d, ".env.before"), read(&d, "compose.yaml"), read(&d, "compose.yaml.before")], [BEFORE, "new", "old"]);
        assert!(with_images("NAME=mandalia\n", &NEW).is_err());
    }

    #[tokio::test]
    async fn a_version_that_does_not_start_is_put_back() {
        let (d, compose) = installed("back");
        let only_old = async |image: &str| if image.ends_with(":1.0.0") { Ok(()) } else { Err("It did not answer within a minute.") };
        let done = replace(&d, &compose, &NEW, only_old).await;
        assert_eq!(done, Err(Failed::PutBack("It did not answer within a minute.")));
        assert_eq!([read(&d, ".env"), read(&d, "compose.yaml")], [BEFORE, "old"]);
        let neither = replace(&d, &compose, &NEW, async |_: &str| Err("Docker could not start it.")).await;
        let said = ended("2.0.0", "mandalia-1.tar.gz", neither);
        assert!(!said.ok && said.message.unwrap().contains("Your data is in the backup mandalia-1.tar.gz."));
        assert_eq!(read(&d, ".env"), BEFORE);
    }

    #[test]
    fn the_folder_of_the_installation_stays_known() {
        let place = |line| Place::read(line).map(|p| p.folder);
        assert_eq!(place("img||C:\\Users\\A B\\.mandalia"), Some("C:\\Users\\A B\\.mandalia".into()));
        // After an update Compose saw the folder inside the helper.
        assert_eq!(place("img|/home/a/.mandalia|/install"), Some("/home/a/.mandalia".into()));
        assert_eq!(place("img||"), None);
        assert!(misread("source: /install/C:/Users/a/mandalia") && !misread("source: C:/Users/a/mandalia\nfile: /install/compose.yaml"));
    }
}
