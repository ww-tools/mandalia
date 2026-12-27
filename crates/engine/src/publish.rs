//! Putting a finished product where it can be seen: a website through Cloudflare's own program and
//! sign-in, an artifact through Claude Code (see `artifact.rs`). The first time always asks. mandalia
//! never opens a folder where a sign-in is kept.
use crate::artifact::new_page_question;
use crate::run::{Out, tail};
use crate::{Engine, git, locked};
use anyhow::{Context, Result, bail, ensure};
use chrono::{DateTime, Utc};
use domain::results::{Ask, Choice};
use domain::{Outcome, PlanState, ProductKind, QuestionKind};
use serde::Serialize;
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use store::work::End;
use store::{PlanRow, Product};
use tokio::io::AsyncReadExt;

pub const VERSION: &str = "4.177.0";

/// What the person sees while a product is being published.
#[derive(Clone, Debug, Serialize)]
pub struct Publishing {
    pub product: String,
    pub state: &'static str,
    pub since: DateTime<Utc>,
    pub link: Option<String>,
    pub code: Option<String>,
    pub message: Option<String>,
}

#[derive(Default)]
pub struct Publisher(Mutex<Option<Publishing>>);

impl Publisher {
    pub fn now(&self) -> Option<Publishing> {
        locked(&self.0).clone()
    }
    pub fn dismiss(&self) {
        let mut shown = locked(&self.0);
        if !shown.as_ref().is_some_and(Publishing::goes_on) {
            *shown = None;
        }
    }
    /// Takes the one place for publishing `product`, which then shows as being prepared. None
    /// when something else has it, and what is shown about that stays as it is.
    pub(crate) fn take(&self, product: &str) -> Option<Place<'_>> {
        let mut shown = locked(&self.0);
        if shown.as_ref().is_some_and(Publishing::goes_on) {
            return None;
        }
        let preparing = Publishing { product: product.to_owned(), state: "preparing", since: Utc::now(), link: None, code: None, message: None };
        Some(Place { publisher: self, before: Some(shown.replace(preparing)) })
    }
}

impl Publishing {
    fn goes_on(&self) -> bool {
        matches!(self.state, "preparing" | "sign_in" | "publishing")
    }
}

/// The place for one publishing. Dropped before the publishing began, it is given back and the
/// line on screen is as before.
pub(crate) struct Place<'a> {
    publisher: &'a Publisher,
    before: Option<Option<Publishing>>,
}

impl Drop for Place<'_> {
    fn drop(&mut self) {
        if let Some(before) = self.before.take() {
            *locked(&self.publisher.0) = before;
        }
    }
}

impl Engine {
    /// The person pressed Publish. Nothing leaves the computer before they say yes to the question.
    /// With `new_page`, they asked for an artifact to get a new page, which is also asked about.
    pub async fn publish(self: &Arc<Self>, p: &Product, new_page: bool) -> Result<()> {
        if p.kind == ProductKind::App {
            return store::refuse("not_public", "This product runs on your own computer only. Ask for a website version to publish it.");
        }
        if new_page && (p.kind != ProductKind::Artifact || p.public_url.is_none()) {
            return store::refuse("no_page", "Only a product that is published as a page in Claude can be published as a new page.");
        }
        if p.released_commit.is_none() {
            return store::refuse("not_built", "There is nothing to publish yet. The first version is still being built.");
        }
        if p.kind == ProductKind::Artifact {
            if !self.sign_in.status().checked {
                self.look_at_sign_in().await?;
            }
            if !self.sign_in.status().signed_in {
                return store::refuse("signed_out", "Claude is not signed in. Sign in under Settings, Claude, then press Publish again.");
            }
        }
        if new_page {
            let why = "The old page stays in Claude, and mandalia no longer updates it.";
            self.store.publish_question(p.id, QuestionKind::PublishNew, &new_page_question(&p.name, false), why).await?;
        } else if p.public_url.is_some() {
            let Some(place) = self.publisher.take(&p.name) else {
                return store::refuse("busy", "Something is being published now. Press Publish it again when that is finished.");
            };
            self.publish_in(place, p);
            return Ok(());
        } else {
            self.store.publish_question(p.id, QuestionKind::Publish, &question(p), "").await?;
        }
        self.tell("state", Some(p.id), None);
        Ok(())
    }

    pub(crate) fn say(&self, p: &Product, state: &'static str, sign_in: Option<(String, String)>, message: Option<String>) {
        let (link, code) = sign_in.unzip();
        *locked(&self.publisher.0) = Some(Publishing { product: p.name.clone(), state, since: Utc::now(), link, code, message });
        self.tell("state", Some(p.id), None);
    }

    /// Publishes if nothing else is being published, and does nothing otherwise.
    pub(crate) fn start_publishing(self: &Arc<Self>, p: &Product) {
        if let Some(place) = self.publisher.take(&p.name) {
            self.publish_in(place, p);
        }
    }

    /// Publishes in the place that was taken for it.
    pub(crate) fn publish_in(self: &Arc<Self>, mut place: Place<'_>, p: &Product) {
        place.before = None;
        self.tell("state", Some(p.id), None);
        let (e, p) = (self.clone(), p.clone());
        tokio::spawn(async move {
            match e.put_online(&p).await {
                Ok(address) => e.say(&p, "done", None, Some(address)),
                Err(why) => e.say(&p, "failed", None, Some(tail(&format!("{why:#}"), 600).to_owned())),
            }
        });
    }

    async fn put_online(&self, p: &Product) -> Result<String> {
        if p.kind == ProductKind::Artifact {
            return self.put_artifact(p).await;
        }
        self.fetch_wrangler().await?;
        if !self.wrangler(None, &["whoami", "--json"], Duration::from_secs(60)).await?.ok {
            self.cloudflare_sign_in(p).await?;
        }
        self.say(p, "publishing", None, None);
        let commit = p.released_commit.as_deref().context("nothing to publish")?;
        let tree = git::must(&self.repo(&p.slug), &["rev-parse", &format!("{commit}^{{tree}}")]).await?;
        let pages = self.manifest(p, commit).await?.run.pages;
        ensure!(self.tree_dir(&tree).join(&pages).is_dir(), "The finished pages are missing.");
        let site = format!("{}:trees/{tree}/{pages}", self.volume("data"));
        let made = self.wrangler(None, &["pages", "project", "create", &p.slug, "--production-branch", "main"], Duration::from_secs(90)).await?;
        let said = made.stdout + &made.stderr;
        if !made.ok && !said.contains("already exists") {
            bail!("Cloudflare did not accept it: {}", plain(&said));
        }
        let sent = self.wrangler(Some(&site), &["pages", "deploy", "/site", "--project-name", &p.slug, "--branch", "main", "--commit-dirty=true"], Duration::from_secs(600)).await?;
        let said = sent.stdout + &sent.stderr;
        ensure!(sent.ok, "Cloudflare did not accept it: {}", plain(&said));
        let address = address(&said).context("Cloudflare gave no address")?;
        self.store.publish_state(p.id, &address).await?;
        Ok(address)
    }

    async fn fetch_wrangler(&self) -> Result<()> {
        let v = self.volume("publisher");
        self.docker.volume(&v).await?;
        let mount = format!("type=volume,src={v},dst=/pub");
        let get = if self.config.scripted {
            "chown 1000:1000 /pub".to_owned()
        } else {
            let install = format!("npm install --prefix /pub/tool --no-audit --no-fund wrangler@{VERSION}");
            format!("[ \"$(cat /pub/version 2>/dev/null)\" = {VERSION} ] || {{ {install} && mkdir -p /pub/home && chown -R 1000:1000 /pub/home && echo {VERSION} > /pub/version; }}")
        };
        let o = self.docker.helper("bridge", &mount, &self.config.step_image, &["sh", "-c", &get], Duration::from_secs(300)).await?;
        ensure!(o.ok, "Cloudflare's program could not be downloaded: {}", tail(&o.stderr, 300));
        Ok(())
    }

    fn wrangler_args(&self, site: Option<&str>, args: &[&str]) -> Vec<String> {
        let mut a: Vec<String> = ["run", "--rm", "--init", "--user", "1000:1000", "--cap-drop", "ALL", "--security-opt", "no-new-privileges", "--network", "bridge"].map(String::from).to_vec();
        a.extend(["--label".into(), format!("mandalia.name={}", self.config.name), "--label".into(), "mandalia.kind=helper".into()]);
        for e in ["HOME=/pub/home", "WRANGLER_SEND_METRICS=false", "NO_COLOR=1"] {
            a.extend(["-e".into(), e.into()]);
        }
        let v = self.volume("publisher");
        a.extend(["--mount".into(), format!("type=volume,src={v},dst=/pub"), "-w".into(), "/tmp".into()]);
        if let Some((volume, inside)) = site.and_then(|s| s.split_once(':')) {
            a.extend(["--mount".into(), format!("type=volume,src={volume},dst=/site,volume-subpath={inside},readonly")]);
        }
        a.push(self.config.step_image.clone());
        if self.config.scripted {
            a.extend(["node".into(), "/opt/mandalia/scripted-wrangler.mjs".into()]);
        } else {
            a.push("/pub/tool/node_modules/.bin/wrangler".into());
        }
        a.extend(args.iter().map(|x| (*x).to_owned()));
        a
    }

    async fn wrangler(&self, site: Option<&str>, args: &[&str], limit: Duration) -> Result<Out> {
        let a = self.wrangler_args(site, args);
        let refs: Vec<&str> = a.iter().map(String::as_str).collect();
        self.docker.call(&refs, limit).await
    }

    /// Asks only for the right to publish pages, and shows the person Cloudflare's page and code.
    async fn cloudflare_sign_in(&self, p: &Product) -> Result<()> {
        let a = self.wrangler_args(None, &["login", "--device", "--browser=false", "--scopes", "account:read", "user:read", "pages:write"]);
        let mut child = tokio::process::Command::new("docker").args(&a).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).kill_on_drop(true).spawn()?;
        let mut out = child.stdout.take().context("no output")?;
        let (mut seen, mut buf, mut shown) = (String::new(), [0u8; 4096], false);
        let read = async {
            loop {
                let n = out.read(&mut buf).await?;
                if n == 0 {
                    return anyhow::Ok(child.wait().await?.success());
                }
                seen.push_str(&String::from_utf8_lossy(&buf[..n]));
                if !shown && let Some(s) = sign_in(&seen) {
                    shown = true;
                    self.say(p, "sign_in", Some(s), None);
                }
            }
        };
        let ok = tokio::time::timeout(Duration::from_secs(400), read).await.unwrap_or(Ok(false))?;
        ensure!(ok, "The Cloudflare sign-in was not finished within five minutes. Press Publish again to get a new code.");
        Ok(())
    }

    /// After a change of what a product may reach, its network is made anew.
    pub async fn forget_network(&self, p: &Product) {
        self.docker.drop_network(&self.app_name(p), &[&format!("{}-engine", self.config.name)]).await;
    }

    /// Stops a plan. A product that never got further than its first plan goes away with it.
    pub async fn cancel_plan(&self, plan: &PlanRow) -> Result<()> {
        for a in self.store.running().await?.into_iter().filter(|a| a.plan_id == Some(plan.id)) {
            self.store.finish(a.id, Outcome::Stopped, &End::default()).await?;
            self.docker.remove(&self.step_name(a.id)).await;
        }
        self.store.plan_state(plan.id, PlanState::Replaced, None).await?;
        let p = self.store.product_by_id(plan.product_id).await?;
        if p.main_commit.is_none() {
            self.remove_product(&p).await?;
        }
        Ok(())
    }
}

/// What is asked before the first publishing.
fn question(p: &Product) -> Ask {
    let (text, yes) = match p.kind {
        ProductKind::Artifact => {
            (format!("Put {} in your Claude account?", p.name), "It becomes a page in your Claude account, which only you can open until you share it there. It uses a little of your Claude plan.")
        }
        ProductKind::App | ProductKind::Website => {
            (format!("Put {} on the public internet?", p.name), "Anyone with its address can open it. It goes to Cloudflare, which is free. The first time, you sign in there.")
        }
    };
    Ask {
        text,
        options: vec![Choice { label: "Publish it".into(), effect: yes.into() }, Choice { label: "Not now".into(), effect: "It stays on this computer only.".into() }],
        recommended: 0,
        drops: None,
        adds: None,
    }
}

/// Cloudflare's page and the code to type there. Only Cloudflare's own address is ever shown.
fn sign_in(text: &str) -> Option<(String, String)> {
    let at = text.find("https://dash.cloudflare.com/")?;
    let link = text[at..].split_whitespace().next()?;
    // Whole lines only, so that half a code is never shown.
    let after = &text[at + text[at..].find("enter the code:")? + "enter the code:".len()..];
    let code = after[..after.trim_start().find('\n').map(|n| n + after.len() - after.trim_start().len())?].trim();
    (!code.is_empty() && code.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')).then(|| (link.to_owned(), code.to_owned()))
}

/// Each upload gets an address of its own, `https://1a2b3c4d.name.pages.dev`. The one that stays has
/// no first part.
fn address(text: &str) -> Option<String> {
    let host = text.split("https://").skip(1).filter_map(|r| r.split(|c: char| c.is_whitespace() || c == '/').next()).find(|h| h.ends_with(".pages.dev"))?;
    let parts: Vec<&str> = host.split('.').collect();
    Some(format!("https://{}", if parts.len() > 3 { parts[1..].join(".") } else { host.to_owned() }))
}

/// The lines that say something, without the banner.
fn plain(text: &str) -> String {
    let lines: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.contains("wrangler") && !l.starts_with('─')).collect();
    tail(&lines.join(" "), 400).to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_one_publishing_can_begin_at_a_time() {
        let publisher = Publisher::default();
        let shown = || publisher.now().map(|p| (p.product, p.state));
        let mut first = publisher.take("Bakery").unwrap();
        first.before = None; // It began.
        for state in ["preparing", "sign_in", "publishing"] {
            locked(&publisher.0).as_mut().unwrap().state = state;
            assert!(publisher.take("Tips").is_none(), "{state}");
            publisher.dismiss();
            assert_eq!(shown(), Some(("Bakery".into(), state)));
        }
        for state in ["done", "failed"] {
            locked(&publisher.0).as_mut().unwrap().state = state;
            // Given back before it began: the line about the last one is there again.
            drop(publisher.take("Tips").unwrap());
            assert_eq!(shown(), Some(("Bakery".into(), state)));
            assert!(publisher.take("Tips").is_some(), "{state}");
        }
        publisher.dismiss();
        drop(publisher.take("Tips").unwrap());
        assert_eq!(shown(), None);
    }

    #[test]
    fn the_code_is_shown_only_when_whole_and_only_for_cloudflare() {
        let text = "To authorize Wrangler, please visit:\n\n  https://dash.cloudflare.com/oauth2/device/verify\n\nand enter the code:\n\n  niaL9h9k\n\nYou have 5 minutes";
        assert_eq!(sign_in(text), Some(("https://dash.cloudflare.com/oauth2/device/verify".into(), "niaL9h9k".into())));
        assert_eq!(sign_in(&text[..text.find("9h9k").unwrap()]), None);
        assert_eq!(sign_in(&text.replace("dash.cloudflare.com", "dash.cloudflare.com.evil.example")), None);
    }

    #[test]
    fn the_lasting_address_is_kept_and_not_that_of_one_upload() {
        assert_eq!(address("Take a peek over at https://1a2b3c4d.book-club.pages.dev"), Some("https://book-club.pages.dev".into()));
        assert_eq!(address("see https://book-club-7xy.pages.dev/ now"), Some("https://book-club-7xy.pages.dev".into()));
        assert_eq!(address("https://developers.cloudflare.com/pages"), None);
    }
}
