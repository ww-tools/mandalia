//! Containers, through the docker program. Every name starts with this installation's name and
//! every object carries its labels, so nothing else on the computer is ever touched.
use crate::run::{Out, run};
use anyhow::{Context, Result, bail};
use std::time::Duration;

const SHORT: Duration = Duration::from_secs(60);

#[derive(Clone, Debug)]
pub struct Docker {
    pub name: String,
}

pub struct Seen {
    pub name: String,
    pub running: bool,
}

/// One container to start.
#[derive(Default)]
pub struct Spec {
    pub name: String,
    pub kind: &'static str,
    pub image: String,
    pub labels: Vec<(String, String)>,
    pub network: Option<String>,
    /// (what, where, read only). `what` is `volume` or `volume:folder/inside`.
    pub mounts: Vec<(String, String, bool)>,
    pub env: Vec<(String, String)>,
    pub cpus: &'static str,
    pub memory: &'static str,
    pub workdir: String,
    pub command: Vec<String>,
}

impl Docker {
    pub async fn call(&self, args: &[&str], limit: Duration) -> Result<Out> {
        run("docker", args, limit).await
    }

    async fn must(&self, args: &[&str]) -> Result<String> {
        let o = self.call(args, SHORT).await?;
        if !o.ok {
            bail!("docker {}: {}", args.first().unwrap_or(&""), o.stderr.trim());
        }
        Ok(o.stdout.trim().to_owned())
    }

    pub async fn answers(&self) -> bool {
        self.call(&["version", "--format", "{{.Server.Version}}"], Duration::from_secs(10)).await.is_ok_and(|o| o.ok)
    }

    /// Processors and memory that containers may use.
    pub async fn size(&self) -> Option<(u64, u64)> {
        let o = self.call(&["info", "--format", "{{.NCPU}} {{.MemTotal}}"], SHORT).await.ok()?;
        let (c, m) = o.stdout.trim().split_once(' ')?;
        Some((c.parse().ok()?, m.parse().ok()?))
    }

    pub fn args(&self, s: &Spec) -> Vec<String> {
        let mut a: Vec<String> = [
            "run",
            "-d",
            "--name",
            &s.name,
            "--init",
            "--user",
            "1000:1000",
            "--cap-drop",
            "ALL",
            "--security-opt",
            "no-new-privileges",
            "--pids-limit",
            "1024",
            "--cpus",
            s.cpus,
            "--memory",
            s.memory,
            "--log-opt",
            "max-size=50m",
        ]
        .map(String::from)
        .to_vec();
        a.extend(["--label".into(), format!("mandalia.name={}", self.name), "--label".into(), format!("mandalia.kind={}", s.kind)]);
        for (k, v) in &s.labels {
            a.extend(["--label".into(), format!("mandalia.{k}={v}")]);
        }
        a.extend(["--network".into(), s.network.clone().unwrap_or_else(|| "none".into())]);
        for (what, to, ro) in &s.mounts {
            let mut m = match what.split_once(':') {
                Some((v, inside)) => format!("type=volume,src={v},dst={to},volume-subpath={inside}"),
                None => format!("type=volume,src={what},dst={to}"),
            };
            if *ro {
                m.push_str(",readonly");
            }
            a.extend(["--mount".into(), m]);
        }
        for (k, v) in &s.env {
            a.extend(["-e".into(), format!("{k}={v}")]);
        }
        if !s.workdir.is_empty() {
            a.extend(["-w".into(), s.workdir.clone()]);
        }
        a.push(s.image.clone());
        a.extend(s.command.iter().cloned());
        a
    }

    pub async fn start(&self, s: &Spec) -> Result<()> {
        let args = self.args(s);
        let refs: Vec<&str> = args.iter().map(String::as_str).collect();
        self.must(&refs).await.map(drop)
    }

    /// Containers of this installation of one kind.
    pub async fn list(&self, kind: &str) -> Result<Vec<Seen>> {
        let (a, b) = (format!("label=mandalia.name={}", self.name), format!("label=mandalia.kind={kind}"));
        let out = self.must(&["ps", "-a", "--filter", &a, "--filter", &b, "--format", "{{.Names}}\t{{.State}}"]).await?;
        Ok(out.lines().filter_map(|l| l.split_once('\t')).map(|(n, s)| Seen { name: n.into(), running: s == "running" }).collect())
    }

    pub async fn exists(&self, container: &str) -> Result<bool> {
        Ok(self.call(&["container", "inspect", container, "--format", "x"], SHORT).await?.ok)
    }

    pub async fn running(&self, container: &str) -> Result<bool> {
        Ok(self.call(&["container", "inspect", container, "--format", "{{.State.Running}}"], SHORT).await?.stdout.trim() == "true")
    }

    /// Exit code, and whether the computer ended it for using too much memory.
    pub async fn ended(&self, container: &str) -> Result<Option<(i32, bool)>> {
        let out = self.must(&["container", "inspect", container, "--format", "{{.State.Running}} {{.State.ExitCode}} {{.State.OOMKilled}}"]).await?;
        let mut w = out.split_whitespace();
        if w.next() == Some("true") {
            return Ok(None);
        }
        let code = w.next().and_then(|c| c.parse().ok()).context("docker gave no exit code")?;
        Ok(Some((code, w.next() == Some("true"))))
    }

    pub async fn remove(&self, container: &str) {
        // Gone already is as good as removed.
        let _ = self.call(&["rm", "-f", container], SHORT).await;
    }

    pub async fn logs(&self, container: &str, lines: u32) -> String {
        self.call(&["logs", "--tail", &lines.to_string(), container], SHORT).await.map(|o| o.stdout + &o.stderr).unwrap_or_default()
    }

    /// A network with no way out. `members` are attached to it, each under a name.
    pub async fn network(&self, net: &str, internal: bool, members: &[(&str, &str)]) -> Result<()> {
        if !self.call(&["network", "inspect", net, "--format", "x"], SHORT).await?.ok {
            let label = format!("mandalia.name={}", self.name);
            let mut a = vec!["network", "create", "--label", &label];
            if internal {
                a.push("--internal");
            }
            a.push(net);
            self.must(&a).await?;
        }
        for (container, alias) in members {
            anyhow::ensure!(self.join(net, container, alias).await?, "the network {net} is gone");
        }
        Ok(())
    }

    /// Attaches a container to a network that is there. False when the network is gone.
    pub async fn join(&self, net: &str, container: &str, alias: &str) -> Result<bool> {
        let o = self.call(&["network", "connect", "--alias", alias, net, container], SHORT).await?;
        if o.ok || o.stderr.contains("already exists") {
            return Ok(true);
        }
        if o.stderr.contains(&format!("network {net} not found")) {
            return Ok(false);
        }
        bail!("docker network connect: {}", o.stderr.trim());
    }

    pub async fn drop_network(&self, net: &str, members: &[&str]) {
        for m in members {
            let _ = self.call(&["network", "disconnect", "-f", net, m], SHORT).await;
        }
        let _ = self.call(&["network", "rm", net], SHORT).await;
    }

    /// A short job of our own as root, such as handing a folder over. Labelled, so that one left by
    /// a crash is found and removed.
    pub async fn helper(&self, network: &str, mount: &str, image: &str, command: &[&str], limit: Duration) -> Result<Out> {
        let label = format!("mandalia.name={}", self.name);
        let mut a = vec!["run", "--rm", "--label", &label, "--label", "mandalia.kind=helper", "--network", network, "--user", "0", "--mount", mount, image];
        a.extend(command);
        self.call(&a, limit).await
    }

    pub async fn volume(&self, name: &str) -> Result<()> {
        let label = format!("mandalia.name={}", self.name);
        self.must(&["volume", "create", "--label", &label, name]).await.map(drop)
    }

    pub async fn drop_volume(&self, name: &str) {
        let _ = self.call(&["volume", "rm", name], SHORT).await;
    }
}
