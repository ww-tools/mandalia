//! Each product's private copy on GitHub: made once, then kept at the product's main. Never forced,
//! never into a repository mandalia did not make, and never with something that looks like a key.
use super::{Gh, Record};
use crate::run::Out;
use crate::{Engine, git};
use anyhow::{Context, Result, anyhow, bail};
use chrono::{TimeDelta, Utc};
use domain::results::{Ask, Choice};
use serde::Deserialize;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use store::Product;
use store::github::Mirror;
use store::rows::Time;

/// What stopped a copy. The settings show these, so they are in plain words.
pub const GONE: &str = "mandalia cannot find the repository on GitHub any more. If you deleted it, choose “Only on this computer” and then keep a copy again to get a new one.";
const DIVERGED: &str = "Something was changed on GitHub, so mandalia stopped updating it there.";
const HELD: &str = "Something that looks like a key or a password is in its files, so nothing was sent. Answer the question about it.";
const A_DAY: &str = "mandalia could not update the copy on GitHub for a day. It keeps trying.";
const SIGN_IN: &str = "GitHub signed you out. Connect again in Settings, GitHub.";
const NOT_THERE: &str = "GitHub does not let mandalia make a repository there. Choose another place in Settings, GitHub.";
const ARCHIVED: &str = "The repository is archived on GitHub, so nothing can be sent. Unarchive it there.";
const ACTIONS: &str = "GitHub did not let mandalia switch off Actions for the repository, so nothing was sent. Allow that on GitHub.";
const TOO_BIG: &str = "GitHub takes no file over 100 MB, and one of this product's files is larger.";
const REFUSED_KEY: &str = "GitHub found a key in the files and refused them.";

/// Something only the person can put right, so it is said at once.
#[derive(Debug)]
struct Needs(&'static str);
impl std::fmt::Display for Needs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}
impl std::error::Error for Needs {}

/// Something that must not be sent. The fingerprint stands for the value, which is nowhere else.
#[derive(Clone, Debug, Deserialize)]
pub(crate) struct Found {
    kind: String,
    /// None for the words that go with a change.
    file: Option<String>,
    id: String,
}

/// What GitHub says of a repository.
#[derive(Deserialize)]
struct Repository {
    id: i64,
    full_name: String,
    private: bool,
    #[serde(default)]
    archived: bool,
}

/// GitHub, as far as one product's copy needs it.
pub(crate) trait Hub {
    /// `gh api` with these.
    async fn api(&self, args: &[&str]) -> Result<Out>;
    /// Git in the product's repository, which it may only read, with GitHub's sign-in.
    async fn git(&self, args: &[&str]) -> Result<Out>;
    /// What is in the history up to `main` that `since` lacks; `all` also looks for passwords and addresses.
    async fn scan(&self, main: &str, since: Option<&str>, all: bool) -> Result<Vec<Found>>;
    fn url(&self, full_name: &str) -> String;
    /// Writes the product's row.
    async fn keep(&self, m: &Mirror) -> Result<()>;
}

pub(crate) struct About<'a> {
    slug: &'a str,
    /// The account signed in, and where new repositories go.
    account: &'a str,
    place: &'a str,
    purpose: &'a str,
}

#[derive(Debug)]
pub(crate) enum Sent {
    Done,
    Diverged,
    /// Nothing was sent. The flag says that the repository is public.
    Held(Vec<Found>, bool),
}

/// Whether there is something to send and no reason to wait.
fn due(m: &Mirror, main: &str, now: Time) -> bool {
    m.on && m.sent.as_deref() != Some(main) && m.state.next.is_none_or(|next| next <= now)
}

/// None when GitHub has no such repository, or does not show it.
fn repository(o: Out) -> Result<Option<Repository>> {
    if o.ok {
        return Ok(Some(serde_json::from_str(&o.stdout).context("GitHub's answer about a repository could not be read")?));
    }
    if o.stderr.contains("HTTP 404") {
        return Ok(None);
    }
    Err(failed(&o))
}

fn failed(o: &Out) -> anyhow::Error {
    if o.stderr.contains("HTTP 401") {
        return Needs(SIGN_IN).into();
    }
    anyhow!("GitHub said: {}", super::said(&o.stderr))
}

/// GitHub's main, none for a repository with nothing in it.
async fn their_main(hub: &impl Hub, url: &str) -> Result<Option<String>> {
    let o = hub.git(&["ls-remote", url]).await?;
    if !o.ok {
        bail!("GitHub could not be read: {}", super::said(&o.stderr));
    }
    Ok(o.stdout.lines().filter_map(|l| l.split_once('\t')).find(|(_, name)| *name == "refs/heads/main").map(|(id, _)| id.to_owned()))
}

/// Makes the product's repository, under its slug or the first of slug-2, slug-3 … that is free.
async fn make(hub: &impl Hub, about: &About<'_>, m: &mut Mirror) -> Result<()> {
    for n in 1..100 {
        let name = if n == 1 { about.slug.to_owned() } else { format!("{}-{n}", about.slug) };
        let full = format!("{}/{name}", about.place);
        let made = match repository(hub.api(&[&format!("repos/{full}")]).await?)? {
            // Taken. It is ours only when it is the one mandalia was making and nothing is in it.
            Some(there) => {
                let ours = m.state.making.as_ref() == Some(&full) && there.full_name.eq_ignore_ascii_case(&full) && there.private;
                if !ours || !hub.git(&["ls-remote", &hub.url(&full)]).await.is_ok_and(|o| o.ok && o.stdout.trim().is_empty()) {
                    continue;
                }
                there
            }
            None => {
                m.state.0.making = Some(full.clone());
                hub.keep(m).await?;
                let at = if about.place == about.account { "user/repos".to_owned() } else { format!("orgs/{}/repos", about.place) };
                let purpose: String = about.purpose.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(350).collect();
                let (name, purpose) = (format!("name={name}"), format!("description={purpose}"));
                let o = hub.api(&["-X", "POST", &at, "-f", &name, "-F", "private=true", "-f", &purpose]).await?;
                if !o.ok && o.stderr.contains("already exists") {
                    continue;
                }
                if !o.ok && o.stderr.contains("HTTP 403") {
                    return Err(Needs(NOT_THERE).into());
                }
                repository(o)?.ok_or(Needs(NOT_THERE))?
            }
        };
        (m.id, m.name, m.state.0.making) = (Some(made.id), Some(made.full_name), None);
        return hub.keep(m).await;
    }
    bail!("every name like {} is taken on GitHub", about.slug)
}

async fn send(hub: &impl Hub, repo: &Path, about: &About<'_>, m: &mut Mirror, main: &str, now: Time) -> Result<Sent> {
    // By its number, which stays when the repository is renamed.
    let there = match m.id {
        Some(id) => Some(repository(hub.api(&[&format!("repositories/{id}")]).await?)?.ok_or(Needs(GONE))?),
        None => None,
    };
    let (mut public, mut theirs) = (false, None);
    if let Some(there) = there {
        if there.archived {
            return Err(Needs(ARCHIVED).into());
        }
        public = !there.private;
        theirs = their_main(hub, &hub.url(&there.full_name)).await?;
        m.name = Some(there.full_name);
    }
    if theirs.as_deref() != Some(main) {
        if let Some(theirs) = &theirs
            && !git::is_ancestor(repo, theirs, main).await?
        {
            return Ok(Sent::Diverged);
        }
        // Public, everything is looked at again: what was fine in private may not be now.
        let since = theirs.as_deref().filter(|_| !public);
        let found: Vec<Found> = hub.scan(main, since, public).await?.into_iter().filter(|f| !m.allowed.contains(&f.id)).collect();
        if !found.is_empty() {
            return Ok(Sent::Held(found, public));
        }
        if m.id.is_none() {
            make(hub, about, m).await?;
        }
        let full = m.name.clone().context("no repository")?;
        // Before anything is in it: files a builder wrote are not to run there.
        if m.sent.is_none() {
            let o = hub.api(&["-X", "PUT", &format!("repos/{full}/actions/permissions"), "-F", "enabled=false"]).await?;
            if !o.ok {
                return Err(if o.stderr.contains("HTTP 403") { Needs(ACTIONS).into() } else { failed(&o) });
            }
        }
        // The very commit that was looked at, and never forced.
        let o = hub.git(&["push", &hub.url(&full), &format!("{main}:refs/heads/main")]).await?;
        if !o.ok {
            let said = o.stderr + &o.stdout;
            return match () {
                () if said.contains("GH001") => Err(Needs(TOO_BIG).into()),
                () if said.contains("GH013") => Err(Needs(REFUSED_KEY).into()),
                () if said.contains("(fetch first)") || said.contains("(non-fast-forward)") => Ok(Sent::Diverged),
                () => Err(anyhow!("GitHub did not take it: {}", super::said(&said))),
            };
        }
    }
    (m.sent, m.sent_at, m.note) = (Some(main.to_owned()), Some(now), None);
    m.state.0 = store::github::Sending::default();
    hub.keep(m).await?;
    Ok(Sent::Done)
}

/// One try, if one is due, with what came of it written down. Returns what has to be asked about.
pub(crate) async fn tried(hub: &impl Hub, repo: &Path, about: &About<'_>, m: &mut Mirror, main: &str, now: Time) -> Result<Option<Ask>> {
    if !due(m, main, now) {
        return Ok(None);
    }
    let mut ask = None;
    match send(hub, repo, about, m, main, now).await {
        Ok(Sent::Done) => return Ok(None),
        Ok(Sent::Held(found, public)) => {
            ask = Some(question(about.slug, &found, public));
            m.state.0.found = found.into_iter().map(|f| f.id).collect();
            m.note = Some(HELD.into());
        }
        Ok(Sent::Diverged) => (m.note, m.state.0.next) = (Some(DIVERGED.into()), Some(now + TimeDelta::hours(1))),
        Err(why) => {
            eprintln!("github: {}: {}", about.slug, super::clean(&format!("{why:#}")));
            let since = *m.state.0.failing_since.get_or_insert(now);
            m.state.0.fails += 1;
            // A minute, then twice as long each time, at most an hour.
            let wait = (60_i64 << (m.state.fails - 1).min(6)).min(3600);
            m.state.0.next = Some(now + TimeDelta::seconds(wait));
            match why.downcast_ref::<Needs>() {
                Some(needs) => m.note = Some(needs.0.into()),
                None if now - since >= TimeDelta::days(1) => m.note = Some(A_DAY.into()),
                None => {}
            }
        }
    }
    hub.keep(m).await?;
    Ok(ask)
}

/// Names the files and the kinds, never a value.
fn question(name: &str, found: &[Found], public: bool) -> Ask {
    let mut all: Vec<String> = found.iter().map(|f| format!("{} in {}", f.kind.replace("token", "key"), f.file.as_deref().unwrap_or("the notes on its changes"))).collect();
    all.sort();
    all.dedup();
    let more = all.len().saturating_sub(3);
    all.truncate(3);
    let more = if more > 0 { format!(" (and {more} more)") } else { String::new() };
    let open = if public { " Its repository on GitHub is public, so anyone could read it." } else { "" };
    let choice = |label: &str, effect: &str| Choice { label: label.into(), effect: effect.into() };
    Ask {
        text: format!("{name} has {}{more}, so nothing was sent to GitHub.{open} What should happen?", all.join(", ")),
        options: vec![
            choice("Keep it on this computer", "Nothing more of this product goes to GitHub. You can switch it on again in its settings."),
            choice("It is not a real key, send it", "It is sent with the rest. mandalia remembers this for what it found here only."),
        ],
        recommended: 0,
        drops: None,
        adds: None,
    }
}

/// The helpers that send one product's copy.
struct Helpers {
    engine: Arc<Engine>,
    gh: Gh,
    product: Product,
}

impl Helpers {
    /// A container that may only read the product's repository.
    fn args(&self, network: &str, env: &[&str], more: &[String], command: &[&str]) -> Vec<String> {
        let c = &self.engine.config;
        let mut a: Vec<String> = ["run", "--rm", "--init", "--user", "1000:1000", "--cap-drop", "ALL", "--security-opt", "no-new-privileges", "--network", network].map(String::from).to_vec();
        a.extend(["--label".into(), format!("mandalia.name={}", c.name), "--label".into(), "mandalia.kind=helper".into()]);
        for e in env {
            a.extend(["-e".into(), (*e).into()]);
        }
        a.extend(["--mount".into(), format!("type=volume,src={},dst=/repo,volume-subpath=repos/{}.git,readonly", self.engine.volume("data"), self.product.slug)]);
        a.extend(more.iter().cloned());
        a.extend(["-w".into(), "/repo".into(), c.step_image.clone()]);
        a.extend(command.iter().map(|x| (*x).to_owned()));
        a
    }

    fn git_args(&self, args: &[&str]) -> Vec<String> {
        let gh = if self.gh.scripted { "node /opt/mandalia/scripted-gh.mjs" } else { "/gh/bin/gh" };
        let sign_in = format!("credential.helper=!{gh} auth git-credential");
        let mut command = vec!["git", "-c", "core.hooksPath=/dev/null", "-c", "credential.helper=", "-c", &sign_in];
        command.extend(args);
        let mount = ["--mount".to_owned(), format!("type=volume,src={},dst=/gh", self.gh.volume)];
        self.args("bridge", &["HOME=/tmp", "GH_CONFIG_DIR=/gh/config", "GH_PROMPT_DISABLED=1", "GIT_TERMINAL_PROMPT=0"], &mount, &command)
    }

    async fn run(&self, args: Vec<String>) -> Result<Out> {
        let refs: Vec<&str> = args.iter().map(String::as_str).collect();
        self.engine.docker.call(&refs, Duration::from_secs(600)).await
    }
}

impl Hub for Helpers {
    async fn api(&self, args: &[&str]) -> Result<Out> {
        let all: Vec<&str> = std::iter::once("api").chain(args.iter().copied()).collect();
        self.gh.call(&all).await
    }

    async fn git(&self, args: &[&str]) -> Result<Out> {
        self.run(self.git_args(args)).await
    }

    async fn scan(&self, main: &str, since: Option<&str>, all: bool) -> Result<Vec<Found>> {
        let command = ["node", "/opt/mandalia/scan.mjs", "/repo", main, since.unwrap_or("-"), if all { "all" } else { "keys" }];
        // A home of its own, so that nothing is taken for the person's.
        let o = self.run(self.args("none", &["HOME=/nonexistent"], &[], &command)).await?;
        if !o.ok {
            bail!("the files could not be looked through: {}", super::said(&o.stderr));
        }
        Ok(serde_json::from_str(&o.stdout)?)
    }

    fn url(&self, full_name: &str) -> String {
        if self.gh.scripted { format!("/gh/github/{full_name}.git") } else { format!("https://github.com/{full_name}.git") }
    }

    async fn keep(&self, m: &Mirror) -> Result<()> {
        self.engine.store.save_mirror(self.product.id, m).await?;
        self.engine.tell("state", Some(self.product.id), None);
        Ok(())
    }
}

impl Engine {
    /// Sends what GitHub lacks, one product after another, beside the loop and outside any product's
    /// turn. What moves while this runs is sent the next time.
    pub fn tend_copies(self: &Arc<Self>) {
        if !self.github.connected() {
            return;
        }
        let Ok(one) = self.github.sending.clone().try_lock_owned() else { return };
        let e = self.clone();
        tokio::spawn(async move {
            let _one = one;
            e.phase("the copies on GitHub", e.send_copies()).await;
        });
    }

    async fn send_copies(self: &Arc<Self>) -> Result<()> {
        for product in self.store.mirrored().await? {
            let Some(Record { account: Some(account), place: Some(place) }) = self.record().await?.filter(|_| self.github.connected()) else { break };
            let repo = self.repo(&product.slug);
            let Some(main) = git::rev(&repo, "main").await? else { continue };
            let mut m = self.store.mirror(product.id).await?;
            if !due(&m, &main, Utc::now()) {
                continue;
            }
            let purpose = self.store.purpose(product.id).await?;
            let about = About { slug: &product.slug, account: &account, place: &place, purpose: &purpose };
            let hub = Helpers { engine: self.clone(), gh: self.gh(), product: product.clone() };
            if let Some(mut ask) = tried(&hub, &repo, &about, &mut m, &main, Utc::now()).await? {
                // The person knows the product by its name.
                ask.text = ask.text.replacen(&product.slug, &product.name, 1);
                self.store.github_question(product.id, &ask).await?;
                self.tell("state", Some(product.id), None);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "copies_tests.rs"]
mod tests;
