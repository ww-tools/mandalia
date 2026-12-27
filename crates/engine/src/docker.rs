//! Containers, through the docker program. Every name starts with this installation's name and
//! every object carries its labels, so nothing else on the computer is ever touched.
use crate::run::{Out, run, run_on};
use anyhow::{Context, Result, bail};
use std::collections::HashMap;
use std::net::IpAddr;
use std::time::Duration;

const SHORT: Duration = Duration::from_secs(60);

#[derive(Clone, Debug)]
pub struct Docker {
    pub name: String,
    /// The docker program and what goes before every call of it. Tests put a stand-in here.
    pub program: Vec<String>,
}

pub struct Seen {
    pub name: String,
    pub running: bool,
    /// Processors and gigabytes it was given above the ordinary; nothing for one with the ordinary.
    pub holds: (u64, u64),
}

/// `--gpus` alone may hand over only the card's tools, not what computes on it.
const GPU: [&str; 4] = ["--gpus", "all", "-e", "NVIDIA_DRIVER_CAPABILITIES=compute,utility"];
/// Tells an app whether it got the card.
const CARD: &str = "GRAPHICS_CARD";

fn seen(line: &str) -> Option<Seen> {
    let mut w = line.split('\t');
    let (name, state) = (w.next()?, w.next()?);
    let mut number = || w.next().and_then(|n| n.parse().ok()).unwrap_or(0);
    Some(Seen { name: name.into(), running: state == "running", holds: (number(), number()) })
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
    pub cpus: u32,
    pub memory_gb: u32,
    /// The NVIDIA card. Only a product's own app is ever given it.
    pub graphics_card: bool,
    pub workdir: String,
    pub command: Vec<String>,
}

impl Docker {
    pub async fn call(&self, args: &[&str], limit: Duration) -> Result<Out> {
        let (program, before) = self.program.split_first().context("no docker program")?;
        let all: Vec<&str> = before.iter().map(String::as_str).chain(args.iter().copied()).collect();
        run(program, &all, limit).await
    }

    async fn must(&self, args: &[&str]) -> Result<String> {
        let o = self.call(args, SHORT).await?;
        if !o.ok {
            bail!("docker {}: {}", args.first().unwrap_or(&""), o.stderr.trim());
        }
        Ok(o.stdout.trim().to_owned())
    }

    /// Runs a program in a running container and gives it something to read.
    pub async fn tell(&self, container: &str, command: &[&str], input: &str) -> Result<()> {
        let (program, before) = self.program.split_first().context("no docker program")?;
        let all: Vec<&str> = before.iter().map(String::as_str).chain(["exec", "-i", container]).chain(command.iter().copied()).collect();
        let o = run_on(program, &all, input, SHORT).await?;
        if !o.ok {
            bail!("docker exec {container}: {}", o.stderr.trim());
        }
        Ok(())
    }

    /// A container's own address on each of its networks.
    pub async fn addresses(&self, container: &str) -> Result<HashMap<String, IpAddr>> {
        #[derive(serde::Deserialize)]
        struct On {
            #[serde(rename = "IPAddress")]
            address: String,
        }
        let said = self.must(&["container", "inspect", container, "--format", "{{json .NetworkSettings.Networks}}"]).await?;
        let all: HashMap<String, On> = serde_json::from_str(&said).context("docker gave no addresses")?;
        Ok(all.into_iter().filter_map(|(net, on)| Some((net, on.address.parse().ok()?))).collect())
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
        let (cpus, memory) = (s.cpus.to_string(), format!("{}g", s.memory_gb));
        // Half of the memory, and counted within it. Docker's own 64 MB can stop PyTorch's data loaders.
        let shared = format!("{}m", s.memory_gb * 512);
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
            &cpus,
            "--memory",
            &memory,
            "--shm-size",
            &shared,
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
        if s.graphics_card {
            a.extend(GPU.map(String::from));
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

    /// Starts a product's app, with the graphics card when it asks for it and a trial with the card
    /// works here. It is told which it got. A card that is missing or fails never stops the start.
    pub async fn start_app(&self, s: &mut Spec, asks_for_card: bool) -> Result<()> {
        s.graphics_card = asks_for_card && self.card_works(&s.image).await;
        if s.graphics_card {
            s.env.push((CARD.into(), "1".into()));
            if self.start(s).await.is_ok() {
                return Ok(());
            }
            // The card worked a moment ago and does not now.
            self.remove(&s.name).await;
            s.graphics_card = false;
            s.env.retain(|(k, _)| k != CARD);
        }
        if asks_for_card {
            s.env.push((CARD.into(), "0".into()));
        }
        self.start(s).await
    }

    /// A trial start: true when a container gets the card and finds an NVIDIA card in it.
    async fn card_works(&self, image: &str) -> bool {
        let name = format!("mandalia.name={}", self.name);
        let mut a = vec!["run", "--rm", "--label", &name, "--label", "mandalia.kind=helper", "--network", "none", "--user", "1000:1000", "--cap-drop", "ALL", "--security-opt", "no-new-privileges"];
        a.extend(GPU);
        a.extend([image, "nvidia-smi", "-L"]);
        self.call(&a, SHORT).await.is_ok_and(|o| o.ok)
    }

    pub async fn has_image(&self, image: &str) -> Result<bool> {
        Ok(self.call(&["image", "inspect", image, "--format", "x"], SHORT).await?.ok)
    }

    /// Containers of this installation of one kind.
    pub async fn list(&self, kind: &str) -> Result<Vec<Seen>> {
        let (a, b) = (format!("label=mandalia.name={}", self.name), format!("label=mandalia.kind={kind}"));
        let out = self.must(&["ps", "-a", "--filter", &a, "--filter", &b, "--format", "{{.Names}}\t{{.State}}\t{{.Label \"mandalia.cpus\"}}\t{{.Label \"mandalia.memory\"}}"]).await?;
        Ok(out.lines().filter_map(seen).collect())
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

#[cfg(test)]
mod tests {
    use super::*;

    fn docker(program: &[&str]) -> Docker {
        Docker { name: "m".into(), program: program.iter().map(|s| (*s).into()).collect() }
    }

    fn spec() -> Spec {
        Spec { name: "m-app-x".into(), kind: "app", image: "step".into(), cpus: 1, memory_gb: 1, ..Spec::default() }
    }

    fn after<'a>(args: &'a [String], flag: &str) -> Vec<&'a str> {
        args.windows(2).filter(|w| w[0] == flag).map(|w| w[1].as_str()).collect()
    }

    #[test]
    fn the_arguments_carry_what_was_asked_and_keep_every_protection() {
        let d = docker(&["docker"]);
        let plain = d.args(&spec());
        assert_eq!((after(&plain, "--cpus"), after(&plain, "--memory"), after(&plain, "--gpus")), (vec!["1"], vec!["1g"], vec![]));
        assert!(!plain.iter().any(|a| a.contains("NVIDIA")));
        let more = d.args(&Spec { cpus: 6, memory_gb: 12, graphics_card: true, ..spec() });
        assert_eq!((after(&more, "--cpus"), after(&more, "--memory"), after(&more, "--gpus")), (vec!["6"], vec!["12g"], vec!["all"]));
        for a in [&plain, &more] {
            assert_eq!((after(a, "--user"), after(a, "--cap-drop"), after(a, "--security-opt")), (vec!["1000:1000"], vec!["ALL"], vec!["no-new-privileges"]));
        }
        // What comes after the image is the product's command, so the card's arguments stand before it.
        assert_eq!(more.last().map(String::as_str), Some("step"));
    }

    #[test]
    fn shared_memory_is_half_of_what_a_container_gets() {
        let d = docker(&["docker"]);
        for (memory_gb, half) in [(1, "512m"), (4, "2048m"), (12, "6144m")] {
            let a = d.args(&Spec { memory_gb, command: vec!["serve".into()], ..spec() });
            assert_eq!(after(&a, "--shm-size"), vec![half]);
            let at = |x: &str| a.iter().position(|w| w == x);
            assert!(at("--shm-size") < at("step"));
        }
    }

    /// A stand-in for docker: it notes every call, and `fails` says which of them do not work.
    async fn stand_in(test: &str, fails: &str) -> (Docker, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("mandalia-card-{test}-{}", std::process::id()));
        tokio::fs::create_dir_all(&dir).await.unwrap();
        let (script, log) = (dir.join("docker.sh"), dir.join("calls"));
        let _ = tokio::fs::remove_file(&log).await;
        let text = format!("echo \"$*\" >> '{}'\ncase \"$*\" in {fails}) exit 1 ;; esac\n", log.display());
        tokio::fs::write(&script, text).await.unwrap();
        (docker(&["sh", script.to_str().unwrap()]), log)
    }

    async fn started(test: &str, fails: &str, asks: bool) -> (Spec, Vec<String>) {
        let (d, log) = stand_in(test, fails).await;
        let mut s = spec();
        d.start_app(&mut s, asks).await.unwrap();
        let calls = tokio::fs::read_to_string(&log).await.unwrap().lines().map(str::to_owned).collect();
        tokio::fs::remove_dir_all(log.parent().unwrap()).await.unwrap();
        (s, calls)
    }

    fn told(s: &Spec) -> Vec<&str> {
        s.env.iter().filter(|(k, _)| k == CARD).map(|(_, v)| v.as_str()).collect()
    }

    #[tokio::test]
    async fn without_a_working_card_the_app_starts_without_it() {
        let (s, calls) = started("works", "nothing", true).await;
        assert_eq!((s.graphics_card, told(&s), calls.len()), (true, vec!["1"], 2));
        assert!(calls[0].starts_with("run --rm") && calls[0].contains("--gpus all") && calls[1].contains("--gpus all"));
        // The trial fails, as it does with no NVIDIA card.
        let (s, calls) = started("none", "*nvidia-smi*", true).await;
        assert_eq!((s.graphics_card, told(&s), calls.len()), (false, vec!["0"], 2));
        assert!(!calls[1].contains("--gpus"));
        // The trial works and the start with the card does not.
        let (s, calls) = started("gone", "'run -d'*--gpus*", true).await;
        assert_eq!((s.graphics_card, told(&s)), (false, vec!["0"]));
        assert!(!calls.last().unwrap().contains("--gpus"));
        // Not asked for: no trial and nothing said.
        let (s, calls) = started("unasked", "nothing", false).await;
        assert_eq!((s.graphics_card, told(&s), calls.len()), (false, vec![], 1));
    }

    #[test]
    fn what_a_container_holds_is_read_from_its_labels() {
        let held = |l| seen(l).map(|s| (s.running, s.holds));
        assert_eq!(held("a\trunning\t6\t12"), Some((true, (6, 12))));
        assert_eq!(held("a\texited\t\t"), Some((false, (0, 0))));
    }
}
