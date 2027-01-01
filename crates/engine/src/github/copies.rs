//! Each product's private copy on GitHub: made once, then kept at the product's main. Never forced,
//! never into a repository mandalia did not make, and never with something that looks like a key.
//! What someone changed there comes into the product only after the person's yes.
use super::{Gh, Record};
use crate::products::{TakenIn, bring_in, is_own_way};
use crate::steps::{own, path};
use crate::{Engine, git, locked, run::Out};
use anyhow::{Context, Result, anyhow, bail};
use chrono::{TimeDelta, Utc};
use domain::results::{Ask, Choice, Criterion};
use domain::{CriterionKind, Priority, Status, TicketType, ladder::FROM_GITHUB};
use serde::Deserialize;
use std::path::{Path, PathBuf};
use std::{sync::Arc, time::Duration, time::Instant};
use store::{Product, Release, github::Mirror, rows::Time, tickets::NewTicket};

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

const NOT_FETCHED: &str = "mandalia could not get the changes from GitHub. It asks again shortly.";
/// The product's home row shows a note that starts so.
const NO_FIT: &str = "The changes on GitHub do not fit";
const BRING: &str = "Bring the changes from GitHub into the product?";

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
    pub(super) kind: String,
    /// None for the words that go with a change.
    pub(super) file: Option<String>,
    pub(super) id: String,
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
    /// GitHub's main as the main of a repository of its own, so that nothing of the product's is
    /// written to from outside.
    async fn fetched(&self, url: &str) -> Result<PathBuf>;
    /// Writes the product's row.
    async fn keep(&self, m: &Mirror) -> Result<()>;
}

pub(crate) struct About<'a> {
    /// The product's present name, and its folder's.
    pub(super) name: &'a str,
    pub(super) folder: &'a str,
    /// The account signed in, and where new repositories go.
    pub(super) account: &'a str,
    pub(super) place: &'a str,
    pub(super) purpose: &'a str,
    /// The tags of its versions, such as refs/tags/v0.2.0.
    pub(super) tags: &'a [String],
}

/// What a repository of a product is to be called.
fn called(name: &str, folder: &str) -> String {
    store::planning::plain(name).unwrap_or_else(|| folder.to_owned())
}

#[derive(Debug)]
pub(crate) enum Sent {
    Done,
    /// GitHub has commits that the product lacks. Its main.
    Diverged(String),
    /// Nothing was sent. The flag says that the repository is public.
    Held(Vec<Found>, bool),
}

/// Whether the product's name asks for another repository name than when that was last dealt with.
fn renaming(m: &Mirror, wanted: &str, now: Time) -> bool {
    m.id.is_some() && m.named.as_deref().is_some_and(|named| named != wanted) && m.state.rename_next.is_none_or(|next| next <= now)
}

/// What the repository is to be called when the product has this name, sooner or later. None when it
/// keeps its own: names are compared to the letter, as GitHub keeps capitals, and one the person
/// changed makes the name theirs. The rename dialog tells this before the yes.
pub fn new_name(m: &Mirror, name: &str, folder: &str) -> Option<String> {
    let (wanted, current) = (called(name, folder), m.name.as_deref()?.rsplit('/').next());
    (m.on && renaming(m, &wanted, Time::MAX_UTC) && current == m.given.as_deref() && current != Some(&wanted)).then_some(wanted)
}

/// Whether there is something to send, to rename or to `look` at, and no reason to wait.
fn due(m: &Mirror, about: &About<'_>, main: &str, look: bool, now: Time) -> bool {
    m.on && (look || m.sent.as_deref() != Some(main) || renaming(m, &called(about.name, about.folder), now)) && m.state.next.is_none_or(|next| next <= now)
}

/// None when the name is taken.
async fn rename(hub: &impl Hub, full: &str, name: &str) -> Result<Option<Repository>> {
    let o = hub.api(&["-X", "PATCH", &format!("repos/{full}"), "-f", &format!("name={name}")]).await?;
    // The words are in the answer itself or in what gh says of it.
    if !o.ok && [&o.stdout, &o.stderr].iter().any(|said| said.contains("already exists")) {
        return Ok(None);
    }
    repository(o)?.context("GitHub did not find the repository to rename").map(Some)
}

/// Renames the repository after the product's new name, if it still has the name mandalia gave it.
/// A taken name is not tried again. Any other failure is, later, and stops nothing.
async fn follow_name(hub: &impl Hub, about: &About<'_>, m: &mut Mirror, now: Time) {
    let wanted = called(about.name, about.folder);
    let Some(full) = m.name.clone().filter(|_| renaming(m, &wanted, now)) else { return };
    // So already, as after a stop between the rename and writing it down.
    if full.rsplit('/').next() == Some(&wanted) {
        m.given = Some(wanted.clone());
    } else if new_name(m, about.name, about.folder).is_some() {
        match rename(hub, &full, &wanted).await {
            Ok(Some(there)) => (m.name, m.given) = (Some(there.full_name), Some(wanted.clone())),
            Ok(None) => {}
            Err(why) => {
                eprintln!("github: {}: {}", about.name, super::clean(&format!("{why:#}")));
                m.state.0.rename_next = Some(now + TimeDelta::hours(1));
                return;
            }
        }
    }
    (m.named, m.state.0.rename_next) = (Some(wanted), None);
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

/// GitHub's main, which from now on can be read in the product's repository. No branch moves.
async fn theirs_in(hub: &impl Hub, repo: &Path, url: &str) -> Result<String> {
    let dir = hub.fetched(url).await?;
    let main = git::must(&dir, &["rev-parse", "main"]).await?;
    git::must(repo, &["fetch", "-q", path(&dir)?, &main]).await?;
    let _ = tokio::fs::remove_dir_all(&dir).await;
    Ok(main)
}

/// Carries out a yes: `theirs`, and nothing newer, becomes part of main.
pub(crate) async fn agreed(hub: &impl Hub, repo: &Path, m: &mut Mirror, theirs: &str, now: Time) -> Result<TakenIn> {
    let dir = hub.fetched(&hub.url(m.name.as_deref().context("no repository")?)).await?;
    (m.note, m.state.0.next, m.state.0.theirs) = (None, None, None);
    // Not there when the history on GitHub was rewritten meanwhile. The next look asks anew.
    let there = git::git(&dir, &["update-ref", "refs/heads/main", theirs]).await?.ok;
    let taken = if there { bring_in(repo, &dir, "Join in the changes from GitHub").await? } else { TakenIn::Nothing };
    if let TakenIn::DoesNotFit(files) = &taken {
        let main = git::must(repo, &["rev-parse", "main"]).await?;
        (m.note, m.state.0.declined) = (Some(no_fit(files)), Some(format!("{theirs} {main}")));
        m.state.0.next = Some(now + TimeDelta::hours(1));
    }
    let _ = tokio::fs::remove_dir_all(&dir).await;
    Ok(taken)
}

/// Makes the product's repository, under its name or the first of name-2, name-3 … that is free.
async fn make(hub: &impl Hub, about: &About<'_>, m: &mut Mirror) -> Result<()> {
    let wanted = called(about.name, about.folder);
    for n in 1..100 {
        let name = if n == 1 { wanted.clone() } else { format!("{wanted}-{n}") };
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
        (m.given, m.named) = (made.full_name.rsplit('/').next().map(str::to_owned), Some(wanted));
        (m.id, m.name, m.state.0.making) = (Some(made.id), Some(made.full_name), None);
        return hub.keep(m).await;
    }
    bail!("every name like {wanted} is taken on GitHub")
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
        m.name = Some(there.full_name.clone());
        follow_name(hub, about, m, now).await;
        theirs = their_main(hub, &hub.url(m.name.as_deref().unwrap_or(&there.full_name))).await?;
    }
    if theirs.as_deref() != Some(main) {
        if let (Some(theirs), Some(full)) = (&theirs, &m.name)
            && !git::is_ancestor(repo, theirs, main).await?
        {
            return Ok(Sent::Diverged(theirs_in(hub, repo, &hub.url(full)).await?));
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
                () if said.contains("(fetch first)") || said.contains("(non-fast-forward)") => Ok(Sent::Diverged(theirs_in(hub, repo, &hub.url(&full)).await?)),
                () => Err(anyhow!("GitHub did not take it: {}", super::said(&said))),
            };
        }
    }
    if let Some(full) = &m.name {
        send_tags(hub, repo, &hub.url(full), about.tags, main).await?;
    }
    // A look that found nothing to do is no update.
    if m.sent.as_deref() != Some(main) || theirs.as_deref() != Some(main) {
        m.sent_at = Some(now);
    }
    (m.sent, m.note) = (Some(main.to_owned()), None);
    m.state.0 = store::github::Sending { rename_next: m.state.rename_next, ..Default::default() };
    hub.keep(m).await?;
    Ok(Sent::Done)
}

/// The tags of finished versions: those on the version's own commit. A copied product has others
/// with the same numbers.
async fn version_tags(repo: &Path, versions: &[Release]) -> Result<Vec<String>> {
    let mut tags = vec![];
    for (name, commit) in versions.iter().filter_map(|r| Some((&r.name, r.commit_hash.as_ref()?))) {
        let tag = tag_of(name);
        if git::rev(repo, &format!("{tag}^{{commit}}")).await?.as_ref() == Some(commit) {
            tags.push(tag);
        }
    }
    Ok(tags)
}

/// Where a product's versions are to be seen outside mandalia.
#[derive(Debug, Default, serde::Serialize)]
pub struct VersionPages {
    /// Where mandalia is downloaded. Only mandalia itself has one.
    pub download: Option<String>,
    /// By version: its files in the copy on GitHub, where that has its tag.
    pub github: std::collections::BTreeMap<i64, String>,
}

impl Engine {
    pub async fn version_pages(&self, p: &Product, versions: &[Release]) -> Result<VersionPages> {
        let mut pages = VersionPages::default();
        let repo = self.repo(p.home());
        if p.main_commit.is_none() {
            return Ok(pages);
        }
        if is_own_way(&repo).await? {
            let o = git::git(&repo, &["cat-file", "blob", "main:release/repository"]).await?;
            pages.download = o.ok.then(|| format!("https://github.com/{}/releases/latest", o.stdout.trim()));
        }
        let (Some(url), Some(sent)) = (&p.github_url, self.store.mirror(p.id).await?.sent) else { return Ok(pages) };
        let tags = version_tags(&repo, versions).await?;
        for r in versions {
            let tag = tag_of(&r.name);
            if tags.contains(&tag) && git::is_ancestor(&repo, &tag, &sent).await? {
                pages.github.insert(r.id, format!("{url}/tree/{}", tag.trim_start_matches("refs/tags/")));
            }
        }
        Ok(pages)
    }
}

fn tag_of(version: &str) -> String {
    format!("refs/tags/v{}", version.trim_start_matches('v'))
}

/// Gives GitHub the version tags it lacks. Only those on what it has been given, and never over a
/// tag that is there.
async fn send_tags(hub: &impl Hub, repo: &Path, url: &str, tags: &[String], main: &str) -> Result<()> {
    if tags.is_empty() {
        return Ok(());
    }
    let o = hub.git(&["ls-remote", "--tags", url]).await?;
    if !o.ok {
        bail!("GitHub could not be read: {}", super::said(&o.stderr));
    }
    let there: Vec<&str> = o.stdout.lines().filter_map(|l| l.split_once('\t')).map(|l| l.1).collect();
    let mut missing = vec![];
    for tag in tags.iter().filter(|t| !there.contains(&t.as_str())) {
        if git::is_ancestor(repo, tag, main).await? {
            missing.push(format!("{tag}:{tag}"));
        }
    }
    if missing.is_empty() {
        return Ok(());
    }
    let mut push = vec!["push", url];
    push.extend(missing.iter().map(String::as_str));
    let o = hub.git(&push).await?;
    if !o.ok {
        bail!("GitHub did not take the tags: {}", super::said(&o.stderr));
    }
    Ok(())
}

/// One try, if one is due, with what came of it written down. Returns what has to be asked about,
/// and why. `look` asks GitHub also when everything was sent.
pub(crate) async fn tried(hub: &impl Hub, repo: &Path, about: &About<'_>, m: &mut Mirror, main: &str, look: bool, now: Time) -> Result<Option<(Ask, String)>> {
    if !due(m, about, main, look, now) {
        return Ok(None);
    }
    let mut ask = None;
    match send(hub, repo, about, m, main, now).await {
        Ok(Sent::Done) => return Ok(None),
        Ok(Sent::Held(found, public)) => {
            ask = Some((question(about.name, &found, public), String::new()));
            (m.state.0.theirs, m.state.0.declined) = (None, None);
            m.state.0.found = found.into_iter().map(|f| f.id).collect();
            m.note = Some(HELD.into());
        }
        Ok(Sent::Diverged(theirs)) => {
            m.state.0.next = Some(now + TimeDelta::hours(1));
            // Said no to, or tried and found not to fit this main: nothing new to ask.
            if m.state.declined == Some(format!("{theirs} {main}")) {
            } else if m.state.declined.as_ref() == Some(&theirs) {
                m.note = Some(DIVERGED.into());
            } else {
                ask = Some(changes_question(repo, main, &theirs).await?);
                (m.note, m.state.0.theirs) = (Some(DIVERGED.into()), Some(theirs));
            }
        }
        Err(why) => {
            eprintln!("github: {}: {}", about.name, super::clean(&format!("{why:#}")));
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

/// Text from GitHub, which anyone with access there chose: one line of it, cut short.
fn shown(text: &str, most: usize) -> String {
    let hidden = |c: char| c.is_control() || matches!(c, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
    let mut all = text.chars().filter(|c| !hidden(*c));
    let mut cut: String = all.by_ref().take(most).collect();
    if all.next().is_some() {
        cut.push('…');
    }
    cut
}

/// "a", "a and b", or the first three and how many more there are.
fn listed(all: &[&str], most: usize, more: &str) -> String {
    let mut named: Vec<String> = all.iter().take(3).map(|x| shown(x, most)).collect();
    if all.len() > 3 {
        named.push(format!("{} {more}", all.len() - 3));
    }
    let last = named.pop().unwrap_or_default();
    if named.is_empty() { last } else { format!("{} and {last}", named.join(", ")) }
}

/// Asks whether to bring in what GitHub's main has and ours lacks, saying how much, by whom and where.
async fn changes_question(repo: &Path, main: &str, theirs: &str) -> Result<(Ask, String)> {
    let new = format!("{main}..{theirs}");
    let count = git::must(repo, &["rev-list", "--count", &new]).await?;
    let authors = git::must(repo, &["log", "--format=%an", &new]).await?;
    let mut by: Vec<&str> = vec![];
    for name in authors.lines() {
        if !by.contains(&name) {
            by.push(name);
        }
    }
    let since = git::git(repo, &["diff", "--name-only", "--no-renames", "-z", &format!("{main}...{theirs}")]).await?;
    // Without a shared history every file of theirs is a change.
    let files = if since.ok { since.stdout } else { git::must(repo, &["ls-tree", "-r", "--name-only", "-z", theirs]).await? };
    let files: Vec<&str> = files.split('\0').filter(|f| !f.is_empty()).collect();
    let made = if count == "1" { "1 change was".to_owned() } else { format!("{count} changes were") };
    let at = if files.is_empty() { "no file".to_owned() } else { listed(&files, 60, "more files") };
    let why = format!("{made} made there, by {}, in {at}.", listed(&by, 40, "others"));
    let choice = |label: &str, effect: &str| Choice { label: label.into(), effect: effect.into() };
    let ask = Ask {
        text: BRING.into(),
        options: vec![
            choice("Bring them in", "They are joined with the finished work and checked before the product runs with them. Say yes only if you know where they come from."),
            choice("Not now", "The product stays as it is, and nothing new is sent to GitHub."),
        ],
        recommended: 1,
        ..Ask::default()
    };
    Ok((ask, why))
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
            choice("Keep it on this computer", "Nothing more of this product goes to GitHub. You can switch it on again on its page, under How it runs."),
            choice("It is not a real key, send it", "It is sent with the rest. mandalia remembers this for what it found here only."),
        ],
        ..Ask::default()
    }
}

/// The helpers that send one product's copy.
pub(super) struct Helpers {
    pub(super) engine: Arc<Engine>,
    pub(super) gh: Gh,
    pub(super) product: Product,
}

impl Helpers {
    /// A container that may only read the product's repository.
    pub(super) fn args(&self, network: &str, env: &[&str], more: &[String], command: &[&str]) -> Vec<String> {
        let c = &self.engine.config;
        let mut a: Vec<String> = ["run", "--rm", "--init", "--user", "1000:1000", "--cap-drop", "ALL", "--security-opt", "no-new-privileges", "--network", network].map(String::from).to_vec();
        a.extend(["--label".into(), format!("mandalia.name={}", c.name)].into_iter().chain(crate::docker::HELPER.map(String::from)));
        for e in env {
            a.extend(["-e".into(), (*e).into()]);
        }
        a.extend(["--mount".into(), format!("type=volume,src={},dst=/repo,volume-subpath=repos/{}.git,readonly", self.engine.volume("data"), self.product.home())]);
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

    pub(super) async fn run(&self, args: Vec<String>) -> Result<Out> {
        let refs: Vec<&str> = args.iter().map(String::as_str).collect();
        self.engine.docker.call(&refs, Duration::from_secs(600)).await
    }
}

impl Hub for Helpers {
    async fn fetched(&self, url: &str) -> Result<PathBuf> {
        let at = format!("github/{}", self.product.home());
        let dir = self.engine.config.data.join(&at);
        let _ = tokio::fs::remove_dir_all(&dir).await;
        tokio::fs::create_dir_all(&dir).await?;
        own(&dir).await?;
        let mut args = self.git_args(&["clone", "-q", "--bare", "--single-branch", "-b", "main", url, "/their"]);
        let mount = format!("type=volume,src={},dst=/their,volume-subpath={at}", self.engine.volume("data"));
        let image = args.iter().position(|a| *a == "-w").context("no working folder")?;
        args.splice(image..image, ["--mount".to_owned(), mount]);
        let o = self.run(args).await?;
        if !o.ok {
            bail!("GitHub could not be read: {}", super::said(&o.stderr));
        }
        Ok(dir)
    }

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
            let repo = self.repo(product.home());
            let Some(main) = git::rev(&repo, "main").await? else { continue };
            let mut m = self.store.mirror(product.id).await?;
            // Once after a start, also with nothing to send: after a restored backup GitHub has more.
            let look = !locked(&self.github.looked_at).contains(&product.id);
            let mut about = About { name: &product.name, folder: product.home(), account: &account, place: &place, purpose: "", tags: &[] };
            if !due(&m, &about, &main, look, Utc::now()) {
                continue;
            }
            let purpose = self.store.purpose(product.id).await?;
            let tags = version_tags(&repo, &self.store.numbered(product.id).await?).await?;
            (about.purpose, about.tags) = (&purpose, &tags);
            let hub = Helpers { engine: self.clone(), gh: self.gh(), product: product.clone() };
            if let Some((ask, why)) = tried(&hub, &repo, &about, &mut m, &main, look, Utc::now()).await? {
                self.store.github_question(product.id, &ask, &why).await?;
                self.tell("state", Some(product.id), None);
            }
            if m.state.fails == 0 {
                locked(&self.github.looked_at).insert(product.id);
            }
        }
        self.look_who_is_public().await
    }

    /// Once an hour, and after publishing: the person can change it on GitHub too.
    async fn look_who_is_public(self: &Arc<Self>) -> Result<()> {
        if !self.github.connected() || locked(&self.github.asked_public).is_some_and(|at| at.elapsed() < Duration::from_secs(3600)) {
            return Ok(());
        }
        *locked(&self.github.asked_public) = Some(Instant::now());
        for card in self.store.products().await? {
            let hub = Helpers { engine: self.clone(), gh: self.gh(), product: card.product };
            if let Err(why) = self.look_whether_public(&hub, &hub.product).await {
                eprintln!("github: {}: {}", hub.product.name, super::clean(&format!("{why:#}")));
            }
        }
        Ok(())
    }

    /// A repository that GitHub does not show is not public. Without an answer, what was known stays.
    pub(crate) async fn look_whether_public(&self, hub: &impl Hub, p: &Product) -> Result<()> {
        let Some(id) = self.store.mirror(p.id).await?.id else { return Ok(()) };
        let public = repository(hub.api(&[&format!("repositories/{id}")]).await?)?.is_some_and(|there| !there.private);
        if public != p.github_public {
            self.store.set_github_public(p.id, public).await?;
            self.tell("state", Some(p.id), None);
        }
        Ok(())
    }

    /// Refuses a yes that could not be carried out, so that the question stays open.
    pub(crate) async fn may_answer_github(&self, product: i64, option: i32) -> Result<()> {
        if option == 0 && self.store.mirror(product).await?.state.theirs.is_some() && !self.github.connected() {
            return store::refuse("not_connected", "GitHub is not connected. Connect it in Settings, GitHub, then answer again.");
        }
        Ok(())
    }

    /// The person's answer about one product's copy: about changes on GitHub, or else about a key.
    pub(crate) async fn answer_github(self: &Arc<Self>, product: i64, option: i32) -> Result<()> {
        let mut m = self.store.mirror(product).await?;
        let Some(theirs) = m.state.0.theirs.take() else {
            if option == 1 {
                self.store.allow_github(product).await?;
            } else {
                self.store.switch_github(product, false, GONE).await?;
            }
            self.tend_copies();
            return Ok(());
        };
        if option != 0 {
            m.state.0.declined = Some(theirs);
            return self.store.save_mirror(product, &m).await;
        }
        let e = self.clone();
        tokio::spawn(async move {
            let p = e.store.product_by_id(product).await;
            match p {
                Ok(p) => e.phase(&format!("the changes of {} from GitHub", p.name), e.bring_from_github(&p, &theirs)).await,
                Err(why) => eprintln!("github: {why:#}"),
            }
            e.tend_copies();
            e.nudge();
        });
        Ok(())
    }

    async fn bring_from_github(self: &Arc<Self>, p: &Product, theirs: &str) -> Result<()> {
        // Not beside the sender, which writes the same row and starts the same helpers.
        let _one = self.github.sending.clone().lock_owned().await;
        let mut m = self.store.mirror(p.id).await?;
        let done = self.join_github(p, &mut m, theirs).await;
        if done.is_err() {
            (m.note, m.state.0.theirs) = (Some(NOT_FETCHED.into()), None);
            m.state.0.next = Some(Utc::now() + TimeDelta::minutes(1));
            locked(&self.github.looked_at).remove(&p.id);
        }
        self.store.save_mirror(p.id, &m).await?;
        self.tell("state", Some(p.id), None);
        done
    }

    async fn join_github(self: &Arc<Self>, p: &Product, m: &mut Mirror, theirs: &str) -> Result<()> {
        let hub = Helpers { engine: self.clone(), gh: self.gh(), product: p.clone() };
        let _turn = self.turn(p.id).await;
        // What waits in the folder comes first, as before every other change to main.
        self.take_in(p).await?;
        if let TakenIn::Took(commit) | TakenIn::Joined(commit) = agreed(&hub, &self.repo(p.home()), m, theirs, Utc::now()).await? {
            self.changed_by_hand(p, &commit).await?;
            self.check_github_changes(p).await?;
            self.hand_over(p).await?;
        }
        Ok(())
    }

    /// The new main goes through the checks, and from there to a release, as a ticket.
    async fn check_github_changes(&self, p: &Product) -> Result<()> {
        let ticket = NewTicket {
            product: p.key.clone(),
            title: "Check the changes from GitHub".into(),
            body: Some("You brought changes from GitHub into the product. It is checked with them, and until that passes the version before goes on running. Keep what was changed there.".into()),
            kind: Some(TicketType::Task),
            priority: Some(Priority::Highest),
            status: Some(Status::Todo),
            estimate: Some(1),
            labels: Some(vec![FROM_GITHUB.into()]),
            criteria: Some(vec![Criterion { kind: CriterionKind::Screen, text: "The product installs and starts with the changes from GitHub.".into(), run: None }]),
            ..NewTicket::default()
        };
        let id = self.store.add_ticket(&ticket, "mandalia").await?;
        self.tell("tickets", Some(p.id), Some(id));
        Ok(())
    }
}

fn no_fit(files: &str) -> String {
    if files.is_empty() {
        return format!("{NO_FIT} the finished work, so neither is copied to the other. Both are kept.");
    }
    let files: Vec<&str> = files.split(", ").collect();
    let files = listed(&files, 60, "more files");
    format!("{NO_FIT} the finished work: both changed the same lines in {files}. Neither is copied to the other, and both are kept. To join them, undo the change to those lines on GitHub.")
}

#[cfg(test)]
#[path = "copies_tests.rs"]
pub(super) mod tests;
