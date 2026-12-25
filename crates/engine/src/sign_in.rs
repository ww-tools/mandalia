//! Claude's own sign-in, run by Claude Code itself. What is typed goes straight to it. The folder
//! where it keeps the sign-in is never opened by mandalia.
use crate::{Engine, locked};
use anyhow::{Context, Result};
use serde::Serialize;
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::mpsc;

pub const VERSION: &str = "2.1.358";

#[derive(Clone, Debug, Default, Serialize)]
pub struct Status {
    pub signed_in: bool,
    pub checked: bool,
    pub ends_at: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Progress {
    pub state: &'static str,
    pub link: Option<String>,
    pub message: Option<String>,
}

pub struct SignIn {
    status: Mutex<Status>,
    progress: Mutex<Progress>,
    code: Mutex<Option<mpsc::Sender<String>>>,
}

impl Default for SignIn {
    fn default() -> Self {
        SignIn { status: Mutex::default(), progress: Mutex::new(Progress { state: "idle", link: None, message: None }), code: Mutex::default() }
    }
}

impl SignIn {
    pub fn status(&self) -> Status {
        locked(&self.status).clone()
    }
    pub fn progress(&self) -> Progress {
        locked(&self.progress).clone()
    }
    pub(crate) fn lost(&self) {
        *locked(&self.status) = Status { signed_in: false, checked: true, ends_at: None };
    }
    fn say(&self, state: &'static str, link: Option<String>, message: Option<String>) {
        *locked(&self.progress) = Progress { state, link, message };
    }
}

impl Engine {
    fn claude_args(&self, interactive: bool) -> Vec<String> {
        let mut a: Vec<String> = ["run", "--rm", "--init", "--user", "1000:1000", "--cap-drop", "ALL", "--security-opt", "no-new-privileges"].map(String::from).to_vec();
        if interactive {
            a.push("-i".into());
        }
        a.extend(["--name".into(), format!("{}-sign-in", self.config.name), "--label".into(), format!("mandalia.name={}", self.config.name), "-e".into(), "HOME=/tmp".into()]);
        for (k, v) in crate::claude::env() {
            a.extend(["-e".into(), format!("{k}={v}")]);
        }
        a.extend([
            "--mount".into(),
            format!("type=volume,src={},dst=/opt/claude,readonly", self.volume("programs")),
            "--mount".into(),
            format!("type=volume,src={},dst=/claude", self.volume("claude")),
            self.config.step_image.clone(),
        ]);
        a
    }

    /// Asks Claude Code whether it is signed in.
    pub async fn look_at_sign_in(&self) -> Result<()> {
        if self.config.scripted {
            *locked(&self.sign_in.status) = Status { signed_in: true, checked: true, ends_at: None };
            return Ok(());
        }
        let mut a = self.claude_args(false);
        // A name of its own, so that a look never gets in the way of a sign-in.
        if let Some(n) = a.iter_mut().find(|x| x.ends_with("-sign-in")) {
            n.push_str("-look");
        }
        a.extend(["/opt/claude/bin/claude", "auth", "status", "--json"].map(String::from));
        let refs: Vec<&str> = a.iter().map(String::as_str).collect();
        let o = self.docker.call(&refs, Duration::from_secs(60)).await?;
        let v: serde_json::Value = serde_json::from_str(o.stdout.trim()).unwrap_or_default();
        let signed_in = v["loggedIn"].as_bool().unwrap_or(false);
        *locked(&self.sign_in.status) = Status { signed_in, checked: true, ends_at: v["loginExpiresAt"].as_str().map(str::to_owned) };
        if signed_in {
            self.store.solved("sign-in").await?;
        }
        self.tell("state", None, None);
        Ok(())
    }

    /// Downloads the one pinned version from the maker's package. Done once.
    async fn fetch_claude(&self) -> Result<()> {
        let v = self.volume("programs");
        let mount = format!("type=volume,src={v},dst=/opt/claude");
        let has = self.docker.call(&["run", "--rm", "--network", "none", "--mount", &mount, &self.config.step_image, "/opt/claude/bin/claude", "--version"], Duration::from_secs(60)).await?;
        if has.stdout.starts_with(VERSION) {
            return Ok(());
        }
        let package = format!("@anthropic-ai/claude-code@{VERSION}");
        let o = self
            .docker
            .call(&["run", "--rm", "--user", "0", "--mount", &mount, &self.config.step_image, "npm", "install", "-g", "--prefix", "/opt/claude", &package], Duration::from_secs(300))
            .await?;
        anyhow::ensure!(o.ok, "Claude Code could not be downloaded: {}", crate::run::tail(&o.stderr, 300));
        Ok(())
    }

    pub async fn start_sign_in(self: &Arc<Self>) -> Result<()> {
        if self.store.settings().await?.terms_accepted_at.is_none() {
            return store::refuse("terms", "Agree to Anthropic's terms first.");
        }
        if matches!(self.sign_in.progress().state, "starting" | "waiting_for_code" | "checking") {
            return Ok(());
        }
        self.sign_in.say("starting", None, None);
        let e = self.clone();
        tokio::spawn(async move {
            if let Err(why) = e.signing_in().await {
                e.sign_in.say("failed", None, Some(format!("{why:#}")));
            }
            *locked(&e.sign_in.code) = None;
            if let Err(why) = e.look_at_sign_in().await {
                eprintln!("sign-in: {why:#}");
            }
            e.nudge();
        });
        Ok(())
    }

    async fn signing_in(&self) -> Result<()> {
        self.fetch_claude().await?;
        self.docker.remove(&format!("{}-sign-in", self.config.name)).await;
        let own = format!("type=volume,src={},dst=/claude", self.volume("claude"));
        self.docker.call(&["run", "--rm", "--network", "none", "--user", "0", "--mount", &own, &self.config.step_image, "chown", "1000:1000", "/claude"], Duration::from_secs(60)).await?;
        let mut a = self.claude_args(true);
        // `script` gives it the terminal it wants.
        a.extend(["script", "-qec", "stty cols 1000; /opt/claude/bin/claude auth login --claudeai", "/dev/null"].map(String::from));
        let mut child = tokio::process::Command::new("docker").args(&a).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).kill_on_drop(true).spawn()?;
        let mut input = child.stdin.take().context("no input")?;
        let mut output = child.stdout.take().context("no output")?;
        let (send, mut codes) = mpsc::channel(1);
        *locked(&self.sign_in.code) = Some(send);
        let (mut seen, mut buf, mut given) = (String::new(), [0u8; 4096], false);
        let limit = tokio::time::sleep(Duration::from_secs(600));
        tokio::pin!(limit);
        loop {
            tokio::select! {
                n = output.read(&mut buf) => {
                    let n = n?;
                    if n == 0 { break; }
                    // Nothing printed after the code is kept: a terminal repeats what is typed.
                    if !given {
                        seen.push_str(&String::from_utf8_lossy(&buf[..n]));
                        if let Some(link) = link(&seen) { self.sign_in.say("waiting_for_code", Some(link), None); }
                    }
                }
                Some(code) = codes.recv() => {
                    given = true;
                    self.sign_in.say("checking", None, None);
                    input.write_all(code.as_bytes()).await?;
                    input.write_all(b"\r").await?;
                    input.flush().await?;
                }
                () = &mut limit => anyhow::bail!("Nobody finished the sign-in within 10 minutes."),
            }
        }
        if child.wait().await?.success() {
            self.sign_in.say("done", None, None);
            Ok(())
        } else {
            anyhow::bail!("Claude did not accept that. Start again and paste the whole code.")
        }
    }

    pub fn give_code(&self, code: &str) -> Result<()> {
        let sender = locked(&self.sign_in.code).clone();
        let clean: String = code.trim().chars().filter(|c| !c.is_control()).collect();
        match sender.map(|s| s.try_send(clean)) {
            Some(Ok(())) => Ok(()),
            Some(Err(_)) | None => store::refuse("no_sign_in", "The sign-in is not waiting for a code. Start it again."),
        }
    }
}

/// Only the maker's own address is ever shown to the person.
fn link(text: &str) -> Option<String> {
    let at = ["https://claude.ai/", "https://claude.com/", "https://platform.claude.com/"].iter().filter_map(|h| text.find(h)).min()?;
    let rest = &text[at..];
    let end = rest.find(|c: char| c.is_whitespace() || c.is_control())?;
    Some(rest[..end].to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_link_is_shown_only_when_whole_and_only_from_anthropic() {
        assert_eq!(link("visit:\r\nhttps://claude.ai/oauth/authorize?a=b\r\nPaste"), Some("https://claude.ai/oauth/authorize?a=b".into()));
        assert_eq!(link("visit: https://claude.ai/oauth/auth"), None);
        assert_eq!(link("visit: https://claude.ai.evil.com/x \n"), None);
    }
}
