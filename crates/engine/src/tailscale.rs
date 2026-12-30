//! The Phone page: Tailscale in a container of its own, serving mandalia and the products to the
//! person's own devices, never to the internet. Its volume is Tailscale's: nothing in it is read.
//! What the program prints may hold the sign-in link, so none of it is ever logged or put in an error.
use crate::run::Out;
use crate::{Engine, FIRST_PORT, Phone, locked};
use anyhow::{Result, ensure};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap};
use std::net::{IpAddr, Ipv4Addr};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const IMAGE: &str = "tailscale/tailscale:v1.92.5";
const SOCKET: &str = "--socket=/tmp/tailscaled.sock";
/// The key under which what is remembered is kept. It is there for as long as this is switched on.
const KEPT: &str = "phone";
const SITE: &str = "https://login.tailscale.com/";
const SHORT: Duration = Duration::from_secs(60);

#[derive(Default, Serialize, Deserialize)]
struct Kept {
    /// Empty until it was connected once.
    host: String,
    login: String,
    from: Option<IpAddr>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    #[default]
    Off,
    Starting,
    SignIn,
    /// The account lets a new device in only after its owner agrees.
    Approve,
    /// The account has to switch secure addresses on.
    Https,
    Connected,
    SignedOut,
    Unreachable,
    Failed,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Shown {
    pub state: State,
    /// Tailscale's own page for the next step.
    pub link: Option<String>,
    pub address: Option<String>,
}

#[derive(Default)]
pub struct Tailscale {
    shown: Mutex<Shown>,
    /// One look or change at a time.
    turn: tokio::sync::Mutex<()>,
    following: AtomicBool,
    tending: AtomicBool,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
struct Status {
    backend_state: String,
    #[serde(rename = "AuthURL")]
    auth_url: String,
    #[serde(rename = "Self")]
    this: Option<Device>,
    user: Option<HashMap<String, User>>,
    cert_domains: Option<Vec<String>>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Device {
    #[serde(rename = "DNSName")]
    name: String,
    #[serde(rename = "UserID")]
    user: u64,
    #[serde(rename = "Online")]
    online: bool,
    #[serde(rename = "KeyExpiry")]
    expires: Option<DateTime<Utc>>,
}

#[derive(Deserialize)]
struct User {
    #[serde(rename = "LoginName")]
    login: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Served {
    #[serde(rename = "TCP")]
    ports: HashMap<u16, serde_json::Value>,
    #[serde(rename = "Web")]
    web: HashMap<String, serde_json::Value>,
}

/// Only Tailscale's own address is ever shown to the person.
fn link(text: &str) -> Option<String> {
    let rest = &text[text.find(SITE)?..];
    Some(rest.split(|c: char| c.is_whitespace() || c.is_control() || c == '"').next()?.to_owned())
}

impl Engine {
    fn tailscale_name(&self) -> String {
        format!("{}-tailscale", self.config.name)
    }

    pub fn phone_shown(&self) -> Shown {
        locked(&self.tailscale.shown).clone()
    }

    fn show(&self, state: State, link: Option<String>, address: Option<String>) {
        let now = Shown { state, link, address };
        let mut shown = locked(&self.tailscale.shown);
        if *shown != now {
            *shown = now;
            self.tell("state", None, None);
        }
    }

    async fn kept_phone(&self) -> Result<Option<Kept>> {
        Ok(self.store.kept(KEPT).await?.and_then(|v| serde_json::from_value(v).ok()))
    }

    /// The address is set for as long as the container may run, also before anyone signed in:
    /// without it, what comes from there would pass for this computer's.
    fn believe(&self, k: &Kept) {
        let from = k.from.unwrap_or(IpAddr::V4(Ipv4Addr::UNSPECIFIED));
        self.set_phone(Some(Phone { host: k.host.clone(), login: k.login.clone(), from }));
    }

    async fn keep_phone(&self, k: &Kept) -> Result<()> {
        self.believe(k);
        self.store.keep(KEPT, Some(&serde_json::to_value(k)?)).await
    }

    /// Runs Tailscale's own command in the container. It is ended there when it waits too long.
    async fn tailscale(&self, args: &[&str]) -> Result<Out> {
        let name = self.tailscale_name();
        let program: &[&str] = if self.config.scripted { &["node", "/opt/mandalia/scripted-tailscale.mjs", "cli"] } else { &["tailscale", SOCKET] };
        let all: Vec<&str> = ["exec", name.as_str(), "timeout", "15"].iter().chain(program).chain(args).copied().collect();
        self.docker.call(&all, SHORT).await
    }

    async fn status(&self) -> Result<Status> {
        let o = self.tailscale(&["status", "--json"]).await?;
        Ok(serde_json::from_str(&o.stdout).unwrap_or_default())
    }

    fn tailscale_image(&self) -> &str {
        if self.config.scripted { &self.config.step_image } else { IMAGE }
    }

    async fn fetch_tailscale(&self) -> Result<()> {
        let image = self.tailscale_image();
        if !self.docker.has_image(image).await? {
            ensure!(self.docker.call(&["pull", "-q", image], Duration::from_secs(600)).await?.ok, "{image} could not be downloaded");
        }
        Ok(())
    }

    /// The container as it should be, running. One of an older version of mandalia is made anew on
    /// the same volume, so it stays signed in.
    async fn run_tailscale(&self) -> Result<IpAddr> {
        let (name, image, net) = (self.tailscale_name(), self.tailscale_image(), format!("{}-core", self.config.name));
        let seen = self.docker.call(&["container", "inspect", &name, "--format", "{{.State.Running}} {{.Config.Image}}"], SHORT).await?;
        match seen.stdout.trim().split_once(' ').filter(|(_, has)| seen.ok && *has == image) {
            Some(("true", _)) => {}
            Some(_) => ensure!(self.docker.call(&["start", &name], SHORT).await?.ok, "{name} does not start"),
            None => {
                self.docker.remove(&name).await;
                self.docker.volume(&name).await?;
                let (label, mount) = (format!("mandalia.name={}", self.config.name), format!("type=volume,src={name},dst=/var/lib/tailscale"));
                // No log at all: the program prints the sign-in link.
                let mut a = vec!["run", "-d", "--name", &name, "--label", &label, "--label", "mandalia.kind=tailscale", "--restart", "unless-stopped", "--network", &net];
                a.extend(["--cap-drop", "ALL", "--security-opt", "no-new-privileges", "--log-driver", "none", "--mount", &mount]);
                if self.config.scripted {
                    a.extend(["--init", image, "node", "/opt/mandalia/scripted-tailscale.mjs"]);
                } else {
                    // Not the image's own start script: it gives up when nobody signs in within a minute.
                    a.extend(["--entrypoint", "tailscaled", image, "--tun=userspace-networking", "--statedir=/var/lib/tailscale", SOCKET]);
                }
                let o = self.docker.call(&a, SHORT).await?;
                ensure!(o.ok, "{name} could not be made: {}", o.stderr.trim());
            }
        }
        self.docker.addresses(&name).await?.remove(&net).ok_or_else(|| anyhow::anyhow!("{name} has no address"))
    }

    /// At the start, before any page is served: whose requests to believe.
    pub async fn resume_phone(&self) {
        let Ok(Some(mut k)) = self.kept_phone().await else { return };
        self.believe(&k);
        self.show(State::Starting, None, None);
        let (name, net) = (self.tailscale_name(), format!("{}-core", self.config.name));
        // Docker may not have started it yet, and only a running one has an address.
        let _ = self.docker.call(&["start", &name], SHORT).await;
        if let Ok(mut all) = self.docker.addresses(&name).await {
            k.from = all.remove(&net);
            self.believe(&k);
        }
    }

    /// The loop's look, beside its other work and one at a time.
    pub(crate) fn tend_phone(self: &Arc<Self>) {
        if !self.tailscale.tending.swap(true, Ordering::SeqCst) {
            let e = self.clone();
            tokio::spawn(async move {
                e.look_at_phone(false).await;
                e.tailscale.tending.store(false, Ordering::SeqCst);
            });
        }
    }

    /// Switches it on, or asks for a new sign-in, and follows until it is connected.
    pub async fn connect_phone(self: &Arc<Self>) -> Result<()> {
        {
            let _turn = self.tailscale.turn.lock().await;
            if self.kept_phone().await?.is_none() {
                self.keep_phone(&Kept::default()).await?;
            }
        }
        if matches!(self.phone_shown().state, State::Off | State::Failed) {
            self.show(State::Starting, None, None);
        }
        if !self.tailscale.following.swap(true, Ordering::SeqCst) {
            let e = self.clone();
            tokio::spawn(async move {
                let since = Instant::now();
                loop {
                    e.look_at_phone(true).await;
                    if matches!(e.phone_shown().state, State::Off | State::Connected | State::Failed) || since.elapsed() > Duration::from_secs(600) {
                        break;
                    }
                    tokio::time::sleep(Duration::from_secs(2)).await;
                }
                e.tailscale.following.store(false, Ordering::SeqCst);
            });
        }
        Ok(())
    }

    /// Finds out how it stands and sets right what is served. `ask` when the person wants to sign in.
    pub async fn look_at_phone(&self, ask: bool) {
        if !matches!(self.kept_phone().await, Ok(Some(_))) {
            return;
        }
        // Outside the turn: a download takes long, and the person may want to cancel.
        let fetched = self.fetch_tailscale().await;
        let _turn = self.tailscale.turn.lock().await;
        let Ok(Some(k)) = self.kept_phone().await else { return };
        let was = !k.host.is_empty();
        let looked = match fetched {
            Ok(()) => self.settle_phone(k, ask).await,
            Err(why) => Err(why),
        };
        if let Err(why) = looked {
            eprintln!("phone: {why:#}");
            self.show(if was { State::Unreachable } else { State::Failed }, None, None);
        }
    }

    async fn settle_phone(&self, mut k: Kept, ask: bool) -> Result<()> {
        let from = Some(self.run_tailscale().await?);
        if k.from != from {
            k.from = from;
            self.keep_phone(&k).await?;
        }
        self.believe(&k);
        let was = !k.host.is_empty();
        let mut s = self.status().await?;
        let expired = s.this.as_ref().and_then(|d| d.expires).is_some_and(|at| at < Utc::now());
        let signed_out = expired || matches!(s.backend_state.as_str(), "NeedsLogin" | "Stopped");
        if signed_out && ask && (s.auth_url.is_empty() || s.backend_state == "Stopped") {
            let mut up = vec!["up", "--hostname=mandalia", "--accept-dns=false", "--timeout=5s"];
            if expired {
                up.push("--force-reauth");
            }
            // It waits for the person, so it ends without success. The link is in the status then.
            self.tailscale(&up).await?;
            s = self.status().await?;
        }
        if signed_out {
            self.show(if was { State::SignedOut } else { State::SignIn }, link(&s.auth_url), None);
            return Ok(());
        }
        if s.backend_state == "NeedsMachineAuth" {
            self.show(State::Approve, Some(format!("{SITE}admin/machines")), None);
            return Ok(());
        }
        let this = s.this.unwrap_or_default();
        let host = this.name.trim_end_matches('.').to_lowercase();
        let login = s.user.unwrap_or_default().remove(&this.user.to_string()).map(|u| u.login).unwrap_or_default();
        if s.backend_state != "Running" || host.is_empty() || login.is_empty() || (was && !this.online) {
            self.show(if was { State::Unreachable } else { State::Starting }, None, None);
        } else if s.cert_domains.unwrap_or_default().is_empty() {
            let shown = self.phone_shown();
            let link = match shown.link.filter(|_| shown.state == State::Https) {
                Some(link) => link,
                // Asked to serve, it says where to switch this on, and waits.
                None => {
                    let o = self.tailscale(&["serve", "--bg", "--https=443", &self.engine_address()]).await?;
                    link(&(o.stdout + &o.stderr)).unwrap_or_else(|| format!("{SITE}admin/dns"))
                }
            };
            self.show(State::Https, Some(link), None);
        } else {
            if (k.host != host) || k.login != login {
                (k.host, k.login) = (host.clone(), login);
                self.keep_phone(&k).await?;
            }
            self.serve_phone(&host).await?;
            self.show(State::Connected, None, Some(format!("https://{host}")));
        }
        Ok(())
    }

    fn engine_address(&self) -> String {
        format!("http://{}-engine:7700", self.config.name)
    }

    /// mandalia at 443 and each product at its port, and nothing else. Never Funnel.
    async fn serve_phone(&self, host: &str) -> Result<()> {
        let o = self.tailscale(&["serve", "status", "--json"]).await?;
        ensure!(o.ok, "what is served could not be read");
        let mut served: Served = serde_json::from_str(&o.stdout).unwrap_or_default();
        // Under a name the computer had before, everything is set up anew.
        if served.web.keys().any(|at| !at.starts_with(&format!("{host}:"))) {
            ensure!(self.tailscale(&["serve", "reset"]).await?.ok, "what is served could not be cleared");
            served.ports.clear();
        }
        let mut wanted: BTreeSet<u16> = self.store.products().await?.iter().filter_map(|c| u16::try_from(FIRST_PORT + c.product.id).ok()).collect();
        wanted.insert(443);
        let target = self.engine_address();
        for port in wanted.iter().filter(|p| !served.ports.contains_key(p)) {
            ensure!(self.tailscale(&["serve", "--bg", &format!("--https={port}"), &target]).await?.ok, "port {port} could not be served");
        }
        for port in served.ports.keys().filter(|p| !wanted.contains(p)) {
            ensure!(self.tailscale(&["serve", &format!("--https={port}"), "off"]).await?.ok, "port {port} could not be closed");
        }
        Ok(())
    }

    /// Signs out, removes the container and its volume, and forgets the address.
    pub async fn disconnect_phone(&self) -> Result<()> {
        let _turn = self.tailscale.turn.lock().await;
        let name = self.tailscale_name();
        // So that the account does not keep a computer that is gone. Without the internet it stays.
        let _ = self.tailscale(&["logout"]).await;
        self.docker.remove(&name).await;
        if self.docker.exists(&name).await? || !self.docker.call(&["volume", "rm", "-f", &name], SHORT).await?.ok {
            return store::refuse("still_there", "It could not be disconnected just now. Try again.");
        }
        self.store.keep(KEPT, None).await?;
        self.set_phone(None);
        self.show(State::Off, None, None);
        Ok(())
    }
}

#[cfg(test)]
mod tests;
