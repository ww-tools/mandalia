//! The person's GitHub account, through GitHub's own program `gh`. Its sign-in lies in a volume of its
//! own, which only the helpers started here are given. mandalia never reads it, and whatever `gh`
//! says is cleaned of anything like a token before it goes anywhere.
mod copies;
pub(crate) mod packages;
pub use copies::{GONE, VersionPages, new_name};
pub(crate) use packages::{PACKAGE_HOSTS, Packages};

use crate::run::{Out, tail};
use crate::{Engine, docker::Docker, locked};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use std::{collections::HashSet, process::Stdio};
use tokio::{io::AsyncReadExt, task::JoinHandle};

pub const VERSION: &str = "2.103.3";
const DEVICE_PAGE: &str = "https://github.com/login/device";
const CODE_LINE: &str = "First copy your one-time code:";
const SIGNED_OUT: &str = "GitHub signed you out. Connect again to go on.";
const UNREACHABLE: &str = "GitHub cannot be reached right now. mandalia tries again by itself.";
const UNREADABLE: &str = "GitHub sent an answer mandalia could not read, so this did not work. Trying again may not help.";
const DISCONNECTED: &str = "Disconnected. Your repositories on GitHub stay as they are. You can also remove “GitHub CLI” at https://github.com/settings/applications.";
/// Where the settings table keeps what is remembered of the connection. Never anything secret.
const KEY: &str = "github";

/// What the person sees.
#[derive(Clone, Debug, Serialize)]
pub struct Shown {
    pub state: &'static str,
    pub link: Option<String>,
    pub code: Option<String>,
    pub account: Option<String>,
    /// Where new repositories can go: the person's own account first, then the organizations.
    pub places: Vec<String>,
    pub place: Option<String>,
    pub message: Option<String>,
}

impl Shown {
    fn only(state: &'static str, message: Option<&str>) -> Shown {
        Shown { state, link: None, code: None, account: None, places: vec![], place: None, message: message.map(str::to_owned) }
    }
    fn signing_in(&self) -> bool {
        matches!(self.state, "starting" | "waiting")
    }
}

/// Kept over a restart.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Record {
    account: Option<String>,
    place: Option<String>,
}

/// What GitHub says about the sign-in.
#[derive(Debug, PartialEq, Eq)]
enum Found {
    NotSignedIn,
    Rejected,
    Unreachable,
    /// GitHub answered, but not with names mandalia can read.
    Unreadable,
    SignedIn {
        account: String,
        organizations: Vec<String>,
    },
}

/// What is shown and remembered after a look. No record means that there is no connection to remember.
fn settle(found: Found, record: Record, before: &Shown) -> (Shown, Option<Record>) {
    match found {
        Found::NotSignedIn if record.account.is_none() => (Shown::only("idle", None), None),
        Found::NotSignedIn | Found::Rejected => (Shown::only("failed", Some(SIGNED_OUT)), Some(record)),
        // Neither no network nor an unreadable answer says anything about the sign-in.
        Found::Unreachable | Found::Unreadable if before.state == "choose_place" || before.message.as_deref() == Some(SIGNED_OUT) => (before.clone(), Some(record)),
        Found::Unreachable => (unknown(&record, before, UNREACHABLE), Some(record)),
        Found::Unreadable => (unknown(&record, before, UNREADABLE), Some(record)),
        Found::SignedIn { account, organizations } => {
            let asked = record.place.filter(|_| record.account.as_ref() == Some(&account));
            let places: Vec<String> = std::iter::once(account.clone()).chain(organizations).collect();
            // Only someone with an organization has something to choose.
            let place = if places.len() == 1 { Some(account.clone()) } else { asked.filter(|p| places.contains(p)) };
            let state = if place.is_some() { "connected" } else { "choose_place" };
            let shown = Shown { state, account: Some(account.clone()), places, place: place.clone(), ..Shown::only(state, None) };
            (shown, Some(Record { account: Some(account), place }))
        }
    }
}

/// What is shown when a look told nothing: what was remembered, and why.
fn unknown(record: &Record, before: &Shown, why: &str) -> Shown {
    match (&record.account, &record.place) {
        (Some(account), Some(place)) => connected(account, place, before, Some(why)),
        _ => Shown::only("failed", Some(why)),
    }
}

/// Connected, as far as is known without asking GitHub.
fn connected(account: &str, place: &str, before: &Shown, message: Option<&str>) -> Shown {
    let mut places = before.places.clone();
    if places.first().map(String::as_str) != Some(account) {
        places = vec![account.to_owned()];
    }
    if !places.iter().any(|p| p == place) {
        places.push(place.to_owned());
    }
    Shown { account: Some(account.to_owned()), places, place: Some(place.to_owned()), ..Shown::only("connected", message) }
}

/// Hides everything that looks like a token: GitHub's beginnings, and any long run without a break.
fn clean(text: &str) -> String {
    let part = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let mut out = String::new();
    let mut rest = text;
    while let Some(first) = rest.chars().next() {
        let end = if part(first) { rest.find(|c| !part(c)).unwrap_or(rest.len()) } else { first.len_utf8() };
        let word = &rest[..end];
        let secret = word.len() >= 32 || ["ghp_", "gho_", "ghu_", "ghs_", "ghr_", "github_pat_"].iter().any(|t| word.contains(t));
        out.push_str(if secret { "[hidden]" } else { word });
        rest = &rest[end..];
    }
    out
}

/// Cleaned first, so that a cut never leaves part of a token without its beginning.
fn said(text: &str) -> String {
    let lines: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.contains(CODE_LINE) && !l.contains(DEVICE_PAGE)).collect();
    tail(&clean(&lines.join(" ")), 300).to_owned()
}

/// GitHub's page and the code to type there, from whole lines only. Only that one address is shown.
fn prompt(text: &str) -> Option<(String, String)> {
    let whole = &text[..text.rfind('\n')?];
    let code = whole.lines().find_map(|l| l.split_once(CODE_LINE))?.1.trim();
    let link = whole.lines().filter(|l| l.contains("Open this URL")).find_map(|l| l.split_whitespace().last())?;
    let four = |p: &str| p.len() == 4 && p.chars().all(|c| c.is_ascii_alphanumeric());
    let fine = code.split_once('-').is_some_and(|(a, b)| four(a) && four(b));
    (fine && link == DEVICE_PAGE).then(|| (link.to_owned(), code.to_owned()))
}

/// The name of an account or organization. Nothing else from `gh` is taken for one. An account that a
/// company manages is `name_shortcode`. GitHub's tokens are all longer than a name can be.
fn login(name: &str) -> Option<String> {
    let fine = !name.is_empty() && name.len() <= 39 && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    fine.then(|| name.to_owned())
}

/// The helpers that run `gh`.
struct Gh {
    docker: Docker,
    volume: String,
    image: String,
    scripted: bool,
}

impl Gh {
    fn sign_in_name(&self) -> String {
        format!("{}-github-sign-in", self.docker.name)
    }

    fn args(&self, container: Option<&str>, args: &[&str]) -> Vec<String> {
        let mut a: Vec<String> = ["run", "--rm", "--init", "--user", "1000:1000", "--cap-drop", "ALL", "--security-opt", "no-new-privileges", "--network", "bridge"].map(String::from).to_vec();
        if let Some(name) = container {
            a.extend(["--name".into(), name.into()]);
        }
        a.extend(["--label".into(), format!("mandalia.name={}", self.docker.name)].into_iter().chain(crate::docker::HELPER.map(String::from)));
        for e in ["HOME=/tmp", "GH_CONFIG_DIR=/gh/config", "GH_PROMPT_DISABLED=1", "GH_NO_UPDATE_NOTIFIER=1", "NO_COLOR=1"] {
            a.extend(["-e".into(), e.into()]);
        }
        a.extend(["--mount".into(), format!("type=volume,src={},dst=/gh", self.volume), "-w".into(), "/tmp".into(), self.image.clone()]);
        if self.scripted {
            a.extend(["node".into(), "/opt/mandalia/scripted-gh.mjs".into()]);
        } else {
            a.push("/gh/bin/gh".into());
        }
        a.extend(args.iter().map(|x| (*x).to_owned()));
        a
    }

    async fn helper(&self, network: &str, command: &[&str], limit: Duration) -> Result<Out> {
        self.docker.volume(&self.volume).await?;
        let mount = format!("type=volume,src={},dst=/gh", self.volume);
        self.docker.helper(network, &mount, &self.image, command, limit).await
    }

    async fn fetch(&self) -> Result<()> {
        let script = include_str!("github/fetch.mjs");
        let get = format!("[ \"$(cat /gh/version 2>/dev/null)\" = {VERSION} ] || exec node --input-type=module -e \"$0\" {VERSION}");
        let command: &[&str] = if self.scripted { &["sh", "-c", "mkdir -p /gh/config && chown -R 1000:1000 /gh"] } else { &["sh", "-c", &get, script] };
        let o = self.helper("bridge", command, Duration::from_secs(300)).await?;
        ensure!(o.ok, "GitHub's program could not be downloaded: {}", said(&o.stderr));
        Ok(())
    }

    /// Removes the sign-in from the volume.
    async fn forget(&self) -> Result<()> {
        let command = ["sh", "-c", "rm -rf /gh/config && mkdir /gh/config && chown 1000:1000 /gh/config"];
        let o = self.helper("none", &command, Duration::from_secs(60)).await?;
        ensure!(o.ok, "The GitHub sign-in could not be removed: {}", said(&o.stderr));
        Ok(())
    }

    /// stdout is left as it is, because a long name looks like a token. It is never shown: only what
    /// `login` takes for a name is used of it.
    async fn call(&self, args: &[&str]) -> Result<Out> {
        let a = self.args(None, args);
        let refs: Vec<&str> = a.iter().map(String::as_str).collect();
        let o = self.docker.call(&refs, Duration::from_secs(60)).await?;
        Ok(Out { stderr: clean(&o.stderr), ..o })
    }

    async fn look(&self) -> Found {
        self.ask().await.unwrap_or_else(|why| {
            eprintln!("github: {}", clean(&format!("{why:#}")));
            Found::Unreachable
        })
    }

    /// `gh auth status` tells whether there is a sign-in. It calls a token invalid also when there
    /// is no network, so whether GitHub refuses it is asked of GitHub.
    async fn ask(&self) -> Result<Found> {
        self.fetch().await?;
        let status = self.call(&["auth", "status", "--hostname", "github.com"]).await?;
        if !status.ok && (status.stdout + &status.stderr).contains("not logged into") {
            return Ok(Found::NotSignedIn);
        }
        let user = self.call(&["api", "user", "--jq", ".login"]).await?;
        let orgs = if user.ok { Some(self.call(&["api", "user/orgs", "--paginate", "--jq", ".[].login"]).await?) } else { None };
        let refused = |o: &Out| !o.ok && o.stderr.contains("HTTP 401");
        if refused(&user) || orgs.as_ref().is_some_and(refused) {
            return Ok(Found::Rejected);
        }
        let Some(orgs) = orgs.filter(|o| o.ok) else { return Ok(Found::Unreachable) };
        // One name that cannot be read spoils the list: leaving it out would not ask where to go.
        let organizations: Option<Vec<String>> = orgs.stdout.lines().map(str::trim).filter(|l| !l.is_empty()).map(login).collect();
        Ok(match (login(user.stdout.trim()), organizations) {
            (Some(account), Some(organizations)) => Found::SignedIn { account, organizations },
            _ => Found::Unreadable,
        })
    }

    /// Runs `gh`'s own sign-in in the browser. `show` is given the page and the code once. Without a
    /// terminal `gh` writes both to stderr. `workflow` lets a later push hold a workflow file.
    async fn sign_in(&self, show: impl Fn(String, String)) -> Result<()> {
        let name = self.sign_in_name();
        self.docker.remove(&name).await;
        let a = self.args(Some(&name), &["auth", "login", "--hostname", "github.com", "--git-protocol", "https", "--web", "--skip-ssh-key", "--insecure-storage", "--scopes", "workflow"]);
        let (program, before) = self.docker.program.split_first().context("no docker program")?;
        let mut child = tokio::process::Command::new(program).args(before).args(&a).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped()).kill_on_drop(true).spawn()?;
        let mut err = child.stderr.take().context("no output")?;
        let (mut seen, mut buf, mut shown) = (Vec::new(), [0u8; 4096], false);
        let read = async {
            loop {
                let n = err.read(&mut buf).await?;
                if n == 0 {
                    return anyhow::Ok(child.wait().await?.success());
                }
                seen.extend_from_slice(&buf[..n]);
                if !shown && let Some((link, code)) = prompt(&String::from_utf8_lossy(&seen)) {
                    shown = true;
                    show(link, code);
                }
            }
        };
        // The code lasts 15 minutes.
        let ended = tokio::time::timeout(Duration::from_secs(960), read).await;
        let Ok(ok) = ended else {
            self.docker.remove(&name).await;
            anyhow::bail!("The code ran out. Connect again to get a new one.");
        };
        ensure!(ok?, "GitHub did not finish the sign-in. {}", said(&String::from_utf8_lossy(&seen)));
        Ok(())
    }
}

pub struct GitHub {
    shown: Mutex<Shown>,
    /// Held by a look, a choice and a disconnect, so that none undoes another.
    turn: tokio::sync::Mutex<()>,
    job: Mutex<Option<JoinHandle<()>>>,
    looked: Mutex<Option<Instant>>,
    /// Held while copies are being sent.
    sending: Arc<tokio::sync::Mutex<()>>,
    /// The products whose copy was looked at since the start.
    looked_at: Mutex<HashSet<i64>>,
    /// When it was last asked which repositories are public.
    pub(crate) asked_public: Mutex<Option<Instant>>,
}

impl GitHub {
    /// Looks at this product's copy again, also when main did not move.
    pub(crate) fn look_again(&self, product: i64) {
        crate::locked(&self.looked_at).remove(&product);
    }
}

impl Default for GitHub {
    fn default() -> Self {
        GitHub {
            shown: Mutex::new(Shown::only("idle", None)),
            turn: tokio::sync::Mutex::default(),
            job: Mutex::default(),
            looked: Mutex::default(),
            sending: Arc::default(),
            looked_at: Mutex::default(),
            asked_public: Mutex::default(),
        }
    }
}

impl GitHub {
    pub fn shown(&self) -> Shown {
        locked(&self.shown).clone()
    }
    pub fn connected(&self) -> bool {
        locked(&self.shown).state == "connected"
    }
}

impl Engine {
    fn gh(&self) -> Gh {
        Gh { docker: self.docker.clone(), volume: self.volume("github"), image: self.config.step_image.clone(), scripted: self.config.scripted }
    }

    async fn record(&self) -> Result<Option<Record>> {
        Ok(self.store.kept(KEY).await?.map(serde_json::from_value).transpose()?)
    }

    async fn remember(&self, record: Option<&Record>) -> Result<()> {
        self.store.keep(KEY, record.map(serde_json::to_value).transpose()?.as_ref()).await
    }

    fn show_github(&self, shown: Shown) {
        *locked(&self.github.shown) = shown;
        self.tell("state", None, None);
    }

    /// At the start: shows what was remembered, until GitHub has been asked.
    pub(crate) async fn restore_github(&self) -> Result<()> {
        if let Some(Record { account: Some(account), place: Some(place) }) = self.record().await? {
            self.show_github(connected(&account, &place, &self.github.shown(), None));
        }
        Ok(())
    }

    /// Asks GitHub again after an hour, or after a minute when it could not be reached.
    pub(crate) fn tend_github(self: &Arc<Self>) {
        let after = if self.github.shown().message.as_deref() == Some(UNREACHABLE) { 60 } else { 3600 };
        let mut looked = locked(&self.github.looked);
        if looked.is_some_and(|t| t.elapsed() < Duration::from_secs(after)) {
            return;
        }
        *looked = Some(Instant::now());
        let e = self.clone();
        tokio::spawn(async move { e.phase("github", e.look_at_github()).await });
    }

    async fn look_at_github(&self) -> Result<()> {
        let _turn = self.github.turn.lock().await;
        if self.github.shown().signing_in() {
            return Ok(());
        }
        // Someone who never connected gets nothing downloaded.
        match self.record().await? {
            Some(record) => self.settle_github(record).await,
            None => Ok(()),
        }
    }

    async fn settle_github(&self, record: Record) -> Result<()> {
        let found = self.gh().look().await;
        let (shown, record) = settle(found, record, &self.github.shown());
        self.remember(record.as_ref()).await?;
        self.show_github(shown);
        Ok(())
    }

    pub async fn connect_github(self: &Arc<Self>) -> Result<()> {
        let _turn = self.github.turn.lock().await;
        if matches!(self.github.shown().state, "starting" | "waiting" | "choose_place" | "connected") {
            return Ok(());
        }
        if self.record().await?.is_none() {
            self.remember(Some(&Record::default())).await?;
        }
        self.show_github(Shown::only("starting", None));
        let e = self.clone();
        *locked(&self.github.job) = Some(tokio::spawn(async move {
            if let Err(why) = e.connecting().await {
                let why = clean(&format!("{why:#}"));
                eprintln!("github: {why}");
                e.show_github(Shown::only("failed", Some(&why)));
            }
        }));
        Ok(())
    }

    async fn connecting(&self) -> Result<()> {
        let gh = self.gh();
        gh.fetch().await?;
        // One account at a time: what an earlier sign-in left goes first.
        gh.forget().await?;
        gh.sign_in(|link, code| self.show_github(Shown { link: Some(link), code: Some(code), ..Shown::only("waiting", None) })).await?;
        let record = self.record().await?.unwrap_or_default();
        self.settle_github(record).await
    }

    pub async fn choose_place(&self, place: &str) -> Result<()> {
        let _turn = self.github.turn.lock().await;
        let mut shown = self.github.shown();
        if !matches!(shown.state, "choose_place" | "connected") || !shown.places.iter().any(|p| p == place) {
            return store::refuse("no_place", "That is not a place new repositories can go. Look at the page again.");
        }
        self.remember(Some(&Record { account: shown.account.clone(), place: Some(place.to_owned()) })).await?;
        (shown.state, shown.place) = ("connected", Some(place.to_owned()));
        self.show_github(shown);
        Ok(())
    }

    /// Removes the sign-in here. GitHub's repositories are left alone.
    pub async fn disconnect_github(&self) -> Result<()> {
        let _turn = self.github.turn.lock().await;
        let job = locked(&self.github.job).take();
        if let Some(job) = job {
            job.abort();
            // Stopped or finished, either way it says nothing more after this.
            let _ = job.await;
        }
        // Stopping a sign-in that is under way is not a disconnect to tell about.
        let done = (!self.github.shown().signing_in()).then_some(DISCONNECTED);
        let gh = self.gh();
        self.docker.remove(&gh.sign_in_name()).await;
        if let Err(why) = gh.forget().await {
            self.show_github(Shown::only("failed", Some("The sign-in could not be removed. Try to disconnect again.")));
            return Err(why);
        }
        self.remember(None).await?;
        self.show_github(Shown::only("idle", done));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PROMPT: &str = "\n! First copy your one-time code: ABCD-1234\nOpen this URL to continue in your web browser: https://github.com/login/device\n";

    #[test]
    fn github_sign_in_shows_only_githubs_address() {
        assert_eq!(prompt(PROMPT), Some((DEVICE_PAGE.into(), "ABCD-1234".into())));
        // Nothing until both lines are whole.
        for end in 0..PROMPT.len() {
            assert_eq!(prompt(&PROMPT[..end]), None, "{}", &PROMPT[..end]);
        }
        for other in ["https://github.com.evil.example/login/device", "https://github.com/login/device/x", "https://github.com/login/device?to=evil", "http://github.com/login/device"] {
            assert_eq!(prompt(&PROMPT.replace(DEVICE_PAGE, other)), None, "{other}");
        }
        assert_eq!(prompt(&PROMPT.replace("ABCD-1234", "<b>-1234")), None);
    }

    /// A stand-in for docker, so that everything gh says is something we chose.
    async fn gh(test: &str, script: &str) -> Gh {
        let file = std::env::temp_dir().join(format!("mandalia-github-{test}-{}", std::process::id()));
        tokio::fs::write(&file, script).await.unwrap();
        let docker = Docker { name: "m".into(), program: vec!["sh".into(), file.to_str().unwrap().into()] };
        Gh { docker, volume: "m-github".into(), image: "step".into(), scripted: false }
    }

    #[tokio::test]
    async fn github_token_is_never_shown() {
        // Put together here, so that the search before mandalia's code is published finds no token in this file.
        let tokens = [format!("gho_{}", "Ab1".repeat(12)), format!("github_{}_{}", "pat", "11ABCDEFG0abc_123"), "0123456789abcdef".repeat(3)];
        let all = tokens.join(" ");
        let hidden = |text: &str| {
            for t in &tokens {
                assert!(!text.contains(t.as_str()) && !text.contains(&t[t.len() - 12..]), "{text}");
            }
        };
        // Everything fails and says the tokens, also after more than is kept of a message.
        let long = format!("echo 'bad {all}' >&2; printf '%0300d\\n' 0 >&2; echo '{all}' >&2; exit 1\n");
        let failing = gh("fails", &format!("case \"$*\" in 'volume create'*) exit 0 ;; esac\n{long}")).await;
        for error in [failing.fetch().await, failing.forget().await, failing.sign_in(|_, _| {}).await] {
            hidden(&format!("{:#}", error.unwrap_err()));
        }
        // gh answers every question with tokens: they reach neither what is shown nor what is kept.
        let talking = gh("talks", &format!("echo '{all}'; echo 'HTTP 500 {all}' >&2\n")).await;
        let o = talking.call(&["api", "user"]).await.unwrap();
        hidden(&o.stderr);
        let (shown, record) = settle(talking.look().await, Record::default(), &Shown::only("idle", None));
        hidden(&serde_json::to_string(&(shown, record)).unwrap());
        assert_eq!(login(&tokens[0]), None);
    }

    fn after(found: Found, record: Record) -> (Shown, Record) {
        let (shown, record) = settle(found, record, &Shown::only("idle", None));
        (shown, record.unwrap())
    }

    fn signed_in(organizations: &[&str]) -> Found {
        Found::SignedIn { account: "ada".into(), organizations: organizations.iter().map(|o| (*o).to_owned()).collect() }
    }

    #[test]
    fn github_place_is_asked_only_with_organizations() {
        let (shown, record) = after(signed_in(&[]), Record::default());
        assert_eq!((shown.state, shown.place.as_deref(), shown.places.len()), ("connected", Some("ada"), 1));
        assert_eq!(record.place.as_deref(), Some("ada"));
        let (shown, record) = after(signed_in(&["club"]), Record::default());
        assert_eq!((shown.state, shown.place, shown.places), ("choose_place", None, vec!["ada".to_owned(), "club".into()]));
        assert_eq!(record.place, None);
        // Asked once: what was chosen is kept, unless it was for another account or is gone.
        let chosen = |account: &str, place: &str| Record { account: Some(account.into()), place: Some(place.into()) };
        assert_eq!(after(signed_in(&["club"]), chosen("ada", "club")).0.state, "connected");
        assert_eq!(after(signed_in(&["club"]), chosen("bob", "club")).0.state, "choose_place");
        assert_eq!(after(signed_in(&["club"]), chosen("ada", "left")).0.state, "choose_place");
    }

    /// What is found when `gh` names this account and this organization.
    async fn named(test: &str, account: &str, organization: &str) -> Found {
        let script = format!("case \"$*\" in *'api user/orgs'*) echo '{organization}' ;; *'api user'*) echo '{account}' ;; esac\n");
        gh(test, &script).await.look().await
    }

    #[tokio::test]
    async fn github_accepts_every_real_account_name() {
        // Managed by a company, as long as a name can be, and one that holds a token's beginning.
        let long = "abcdefghijklmnopqrstuvwxyzabcdefghijklm";
        assert_eq!(long.len(), 39);
        for (i, name) in ["ada_acme", "hugho_acme", &long[..32], long].into_iter().enumerate() {
            let found = named(&format!("name{i}"), name, name).await;
            assert_eq!(found, Found::SignedIn { account: name.into(), organizations: vec![name.into()] });
        }
    }

    #[tokio::test]
    async fn an_unreadable_answer_is_not_taken_for_no_network() {
        for (i, (account, organization)) in [("<html>", "club"), ("ada", "<html>")].into_iter().enumerate() {
            let found = named(&format!("unreadable{i}"), account, organization).await;
            assert_eq!(found, Found::Unreadable);
            let (shown, _) = after(found, Record::default());
            assert_eq!((shown.state, shown.message.as_deref()), ("failed", Some(UNREADABLE)));
        }
        let record = Record { account: Some("ada".into()), place: Some("ada".into()) };
        let (shown, _) = after(Found::Unreadable, record);
        assert_eq!((shown.state, shown.message.as_deref()), ("connected", Some(UNREADABLE)));
    }

    #[tokio::test]
    async fn no_network_is_not_taken_for_signed_out() {
        let record = Record { account: Some("ada".into()), place: Some("ada".into()) };
        let looked = |said: &str| format!("case \"$*\" in *'auth status'*) echo 'The token is invalid' >&2; exit 1 ;; *' api '*) echo '{said}' >&2; exit 1 ;; esac\n");
        let offline = gh("offline", &looked("error connecting to api.github.com")).await.look().await;
        let refused = gh("refused", &looked("gh: Bad credentials (HTTP 401)")).await.look().await;
        assert_eq!((&offline, &refused), (&Found::Unreachable, &Found::Rejected));
        let (shown, _) = after(offline, record.clone());
        assert_eq!((shown.state, shown.message.as_deref()), ("connected", Some(UNREACHABLE)));
        let (shown, _) = after(refused, record);
        assert_eq!((shown.state, shown.message.as_deref()), ("failed", Some(SIGNED_OUT)));
        // Never signed in: nothing to say.
        assert_eq!(settle(Found::NotSignedIn, Record::default(), &shown).1, None);
    }
}
