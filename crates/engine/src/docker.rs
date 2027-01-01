//! Containers, through the docker program. Every name starts with this installation's name and
//! every object carries its labels, so nothing else on the computer is ever touched.
use crate::run::{Out, run_on, run_with};
use anyhow::{Context, Result, bail};
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::net::IpAddr;
use std::time::Duration;

const SHORT: Duration = Duration::from_secs(60);

/// Where the networks' ranges are cut from: far from what homes and Docker itself commonly use.
/// The second is for a computer where something else holds the first.
const POOLS: [&str; 2] = ["10.213", "172.29"];
/// Ranges of 32 addresses in a pool; 29 are for containers, far more than one network ever holds.
const SLOTS: u64 = 2048;
/// Ranges tried in each pool before giving up. With several hundred networks most are still free.
const TRIES: u64 = 64;
const NO_RANGE: &str = "Docker has no free network address left for mandalia. Stop a product you do not need, or remove Docker networks that you no longer use, then try again.";

/// The ranges to try for a network, in turn. Where it starts comes from the name, so that networks
/// made at the same moment, also by several mandalias, seldom ask for the same one.
fn ranges(net: &str) -> impl Iterator<Item = String> {
    let mut h = std::hash::DefaultHasher::new();
    net.hash(&mut h);
    let start = h.finish() % SLOTS;
    // An odd step comes to no range twice.
    POOLS.iter().flat_map(move |pool| (0..TRIES).map(move |i| (start + i * 97) % SLOTS).map(move |slot| format!("{pool}.{}.{}/27", slot / 8, slot % 8 * 32)))
}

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
    /// Whether it was given keys.
    pub keyed: bool,
}

/// What a container uses at one moment: processors and bytes of memory.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Use {
    pub cpus: f64,
    pub memory: u64,
}

/// A line such as `name\t250.3%\t1.5GiB / 9GiB`.
fn used(line: &str) -> Option<(String, Use)> {
    let mut w = line.split('\t');
    let (name, cpu, memory) = (w.next()?, w.next()?, w.next()?);
    let amount = memory.split_once('/')?.0.trim();
    let (number, unit) = amount.split_at(amount.find(|c: char| c.is_ascii_alphabetic())?);
    let unit = [("B", 0), ("KiB", 10), ("MiB", 20), ("GiB", 30), ("TiB", 40)].into_iter().find(|u| u.0 == unit)?.1;
    let memory = (number.parse::<f64>().ok()? * (1u64 << unit) as f64) as u64;
    Some((name.into(), Use { cpus: cpu.strip_suffix('%')?.parse::<f64>().ok()? / 100.0, memory }))
}

/// What marks a `docker run` built by hand, not from a `Spec`, as a helper's.
pub const HELPER: [&str; 4] = ["--label", "mandalia.kind=helper", "--oom-score-adj", "1000"];
/// Which kinds the kernel ends first when memory runs out, the higher the sooner. The others, apps and
/// timed jobs, keep the ordinary standing; nothing goes below it. The value counts beside the memory
/// used, so only the highest puts a small step before an app that holds most of the memory. A used
/// product's copy goes before a real app, but after the step that would see it vanish.
const STANDING: [(&str, &str); 3] = [("step", HELPER[3]), ("helper", HELPER[3]), ("beside", "500")];

/// `--gpus` alone may hand over only the card's tools, not what computes on it.
const GPU: [&str; 4] = ["--gpus", "all", "-e", "NVIDIA_DRIVER_CAPABILITIES=compute,utility"];
/// Tells an app whether it got the card.
const CARD: &str = "GRAPHICS_CARD";

fn seen(line: &str) -> Option<Seen> {
    let mut w = line.split('\t');
    let (name, state) = (w.next()?, w.next()?);
    let mut number = || w.next().and_then(|n| n.parse().ok()).unwrap_or(0);
    Some(Seen { name: name.into(), running: state == "running", holds: (number(), number()), keyed: w.next().is_some_and(|k| !k.is_empty()) })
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
    /// As `env`, but no value stands in the command: it is in the environment of the docker program.
    pub secrets: Vec<(String, String)>,
    pub cpus: u32,
    pub memory_gb: u32,
    /// The NVIDIA card. Only a product's own app is ever given it.
    pub graphics_card: bool,
    pub workdir: String,
    pub command: Vec<String>,
}

impl Docker {
    pub async fn call(&self, args: &[&str], limit: Duration) -> Result<Out> {
        self.call_with(args, &[], limit).await
    }

    async fn call_with(&self, args: &[&str], env: &[(&str, &str)], limit: Duration) -> Result<Out> {
        let (program, before) = self.program.split_first().context("no docker program")?;
        let all: Vec<&str> = before.iter().map(String::as_str).chain(args.iter().copied()).collect();
        run_with(program, &all, env, limit).await
    }

    async fn must(&self, args: &[&str]) -> Result<String> {
        self.must_with(args, &[]).await
    }

    async fn must_with(&self, args: &[&str], env: &[(&str, &str)]) -> Result<String> {
        let o = self.call_with(args, env, SHORT).await?;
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

    /// What every running container uses now, in one call. None when that cannot be told. All are
    /// asked about, as all take memory, and one that ends meanwhile would fail a call that names it.
    pub async fn stats(&self) -> Option<Vec<(String, Use)>> {
        let o = self.call(&["stats", "--no-stream", "--format", "{{.Name}}\t{{.CPUPerc}}\t{{.MemUsage}}"], SHORT).await.ok()?;
        o.ok.then(|| o.stdout.lines().filter_map(used).collect())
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
        let standing = STANDING.iter().find(|x| x.0 == s.kind);
        a.extend(standing.into_iter().flat_map(|x| ["--oom-score-adj".into(), x.1.into()]));
        // So that `given` knows which of its variables are keys.
        if !s.secrets.is_empty() {
            let names: Vec<&str> = s.secrets.iter().map(|(k, _)| k.as_str()).collect();
            a.extend(["--label".into(), format!("mandalia.keys={}", names.join(","))]);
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
        // First, so that what mandalia sets under the same name wins.
        a.extend(s.secrets.iter().flat_map(|(k, _)| ["-e".into(), k.clone()]));
        a.extend(s.env.iter().flat_map(|(k, v)| ["-e".into(), format!("{k}={v}")]));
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
        let env: Vec<(&str, &str)> = s.secrets.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        self.must_with(&refs, &env).await.map(drop)
    }

    /// Runs one short program to its end, with every protection of a step. One that does not end
    /// in time is removed.
    pub async fn run_to_end(&self, s: &Spec, limit: Duration) -> Result<Out> {
        let mut args = self.args(s);
        args[1] = "--rm".into();
        let refs: Vec<&str> = args.iter().map(String::as_str).collect();
        let out = self.call(&refs, limit).await;
        if out.is_err() {
            self.remove(&s.name).await;
        }
        out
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
        let mut a = vec!["run", "--rm", "--label", &name, "--network", "none", "--user", "1000:1000", "--cap-drop", "ALL", "--security-opt", "no-new-privileges"];
        a.extend(HELPER.into_iter().chain(GPU).chain([image, "nvidia-smi", "-L"]));
        self.call(&a, SHORT).await.is_ok_and(|o| o.ok)
    }

    pub async fn has_image(&self, image: &str) -> Result<bool> {
        Ok(self.call(&["image", "inspect", image, "--format", "x"], SHORT).await?.ok)
    }

    /// Makes an image from a Dockerfile alone, with nothing of this computer's beside it.
    pub async fn build(&self, image: &str, dockerfile: &str, limit: Duration) -> Result<Out> {
        let (program, before) = self.program.split_first().context("no docker program")?;
        let all: Vec<&str> = before.iter().map(String::as_str).chain(["build", "--progress=plain", "-t", image, "-"]).collect();
        run_on(program, &all, dockerfile, limit).await
    }

    /// The images of tools this installation made. Never a step image.
    pub async fn images_of_tools(&self) -> Result<Vec<String>> {
        let label = format!("label=mandalia.name={}", self.name);
        let out = self.must(&["image", "ls", "--filter", &label, "--filter", "label=mandalia.kind=tools", "--format", "{{.Repository}}:{{.Tag}}"]).await?;
        Ok(out.lines().filter(|l| !l.contains("<none>")).map(str::to_owned).collect())
    }

    /// One that a container still uses stays.
    pub async fn remove_image(&self, image: &str) {
        let _ = self.call(&["image", "rm", image], SHORT).await;
    }

    /// Containers of this installation of one kind.
    pub async fn list(&self, kind: &str) -> Result<Vec<Seen>> {
        let (a, b) = (format!("label=mandalia.name={}", self.name), format!("label=mandalia.kind={kind}"));
        let out = self
            .must(&["ps", "-a", "--filter", &a, "--filter", &b, "--format", "{{.Names}}\t{{.State}}\t{{.Label \"mandalia.cpus\"}}\t{{.Label \"mandalia.memory\"}}\t{{.Label \"mandalia.keys\"}}"])
            .await?;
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

    /// What a check's container was started for. None when there is no container of that name.
    pub async fn check_of(&self, container: &str) -> Result<Option<String>> {
        let out = self.call(&["container", "inspect", container, "--format", "{{index .Config.Labels \"mandalia.check\"}}"], SHORT).await?;
        Ok(out.ok.then(|| out.stdout.trim().to_owned()))
    }

    pub async fn remove(&self, container: &str) {
        // Gone already is as good as removed.
        let _ = self.call(&["rm", "-f", container], SHORT).await;
    }

    /// A container's id, and the keys it was really given: those saved may have changed since.
    pub async fn given(&self, container: &str) -> Result<(String, Vec<(String, String)>)> {
        #[derive(serde::Deserialize)]
        struct Said {
            id: String,
            env: Vec<String>,
            /// Docker may say null for a label that is not there.
            keys: Option<String>,
        }
        let format = r#"{"id":{{json .Id}},"env":{{json .Config.Env}},"keys":{{json (index .Config.Labels "mandalia.keys")}}}"#;
        let said = self.must(&["container", "inspect", container, "--format", format]).await?;
        let said: Said = serde_json::from_str(&said).context("docker did not say what the container was given")?;
        let names: Vec<&str> = said.keys.as_deref().unwrap_or_default().split(',').collect();
        let keys = said.env.iter().filter_map(|e| e.split_once('=')).filter(|(k, _)| names.contains(k));
        Ok((said.id, keys.map(|(k, v)| (k.to_owned(), v.to_owned())).collect()))
    }

    pub async fn logs(&self, container: &str, lines: u32) -> String {
        self.call(&["logs", "--tail", &lines.to_string(), container], SHORT).await.map(|o| o.stdout + &o.stderr).unwrap_or_default()
    }

    /// A network with no way out. `members` are attached to it, each under a name.
    pub async fn network(&self, net: &str, internal: bool, members: &[(&str, &str)]) -> Result<()> {
        if !self.call(&["network", "inspect", net, "--format", "x"], SHORT).await?.ok {
            self.create_network(net, internal).await?;
        }
        for (container, alias) in members {
            anyhow::ensure!(self.join(net, container, alias).await?, "the network {net} is gone");
        }
        Ok(())
    }

    /// Makes a network with a small range of its own. Docker's own choice of range is so large that
    /// about 30 networks use up all it has. A range that is taken is refused, and the next is tried.
    async fn create_network(&self, net: &str, internal: bool) -> Result<()> {
        let label = format!("mandalia.name={}", self.name);
        for range in ranges(net) {
            let mut a = vec!["network", "create", "--label", &label, "--subnet", &range];
            if internal {
                a.push("--internal");
            }
            a.push(net);
            let o = self.call(&a, SHORT).await?;
            if o.ok {
                return Ok(());
            }
            // "Pool overlaps with other one", or "networks have overlapping IPv4".
            if !o.stderr.contains("overlap") {
                bail!("docker network create: {}", o.stderr.trim());
            }
        }
        store::refuse("no_network", NO_RANGE)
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
        if let Some(why) = self.must(&["network", "rm", net]).await.err().filter(|why| !why.to_string().contains(&format!("network {net} not found"))) {
            eprintln!("{net}: {why:#}");
        }
    }

    /// Removes a container and the network of its name. A network holds its range until it is
    /// removed, and counts as in use while the engine is on it, so neither is left behind.
    pub async fn close(&self, name: &str, engine: &str) {
        self.remove(name).await;
        // A timed job may still be on it, and a network with a container on it is not removed.
        let on = self.must(&["network", "inspect", name, "--format", "{{range .Containers}}{{println .Name}}{{end}}"]).await.unwrap_or_default();
        let mut members = vec![engine];
        for m in on.lines().filter(|m| *m != engine) {
            members.extend(self.must(&["container", "inspect", m, "--format", "{{index .Config.Labels \"mandalia.name\"}}"]).await.is_ok_and(|label| label == self.name).then_some(m));
        }
        self.drop_network(name, &members).await;
    }

    /// A short job of our own as root, such as handing a folder over. Labelled, so that one left by
    /// a crash is found and removed.
    pub async fn helper(&self, network: &str, mount: &str, image: &str, command: &[&str], limit: Duration) -> Result<Out> {
        let label = format!("mandalia.name={}", self.name);
        let mut a = vec!["run", "--rm", "--label", &label, "--network", network, "--user", "0", "--mount", mount];
        a.extend(HELPER.into_iter().chain([image]).chain(command.iter().copied()));
        self.call(&a, limit).await
    }

    pub async fn volume(&self, name: &str) -> Result<()> {
        let label = format!("mandalia.name={}", self.name);
        self.must(&["volume", "create", "--label", &label, name]).await.map(drop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn docker(program: &[&str]) -> Docker {
        Docker { name: "m".into(), program: program.iter().map(|s| (*s).into()).collect() }
    }

    #[test]
    fn what_docker_says_a_container_uses_is_read() {
        let at = |l| used(l).map(|(n, u)| (n, u.cpus, u.memory));
        assert_eq!(at("m-app-x\t250.00%\t1.5GiB / 9GiB"), Some(("m-app-x".into(), 2.5, 3 << 29)));
        assert_eq!(at("m-engine\t0.00%\t33.5MiB / 13.65GiB"), Some(("m-engine".into(), 0.0, 67 << 19)));
        assert_eq!(at("m-job\t--\t-- / --"), None);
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

    #[tokio::test]
    async fn a_key_is_never_on_the_command_line() {
        let (d, log) = stand_in("key", "nothing").await;
        let dir = log.parent().unwrap().to_owned();
        // It also notes what it was given in its environment.
        let script = format!("echo \"$*\" >> '{}'\necho \"$SERVICE_KEY\" >> '{}'\n", log.display(), dir.join("given").display());
        tokio::fs::write(dir.join("docker.sh"), script).await.unwrap();
        let value = ["made", "up", "value"].join("-");
        d.start(&Spec { secrets: vec![("SERVICE_KEY".into(), value.clone())], ..spec() }).await.unwrap();
        let calls = tokio::fs::read_to_string(&log).await.unwrap();
        assert!(calls.contains(" -e SERVICE_KEY ") && !calls.contains(&value), "{calls}");
        assert_eq!(tokio::fs::read_to_string(dir.join("given")).await.unwrap().trim(), value);
        tokio::fs::remove_dir_all(dir).await.unwrap();
    }

    #[tokio::test]
    async fn a_step_is_ended_before_an_app_when_memory_runs_out() {
        let d = docker(&["docker"]);
        for (kind, standing) in [("step", vec!["1000"]), ("helper", vec!["1000"]), ("beside", vec!["500"]), ("app", vec![]), ("job", vec![])] {
            let a = d.args(&Spec { kind, ..spec() });
            assert_eq!(after(&a, "--oom-score-adj"), standing, "{kind}");
            // Behind the image it would be the program's argument, not Docker's.
            assert_eq!(a.last().map(String::as_str), Some("step"), "{kind}");
        }
        // The helpers that are started without a `Spec`.
        let (d, log) = stand_in("oom", "nothing").await;
        d.helper("none", "type=volume,src=v,dst=/v", "step", &["true"], SHORT).await.unwrap();
        d.card_works("step").await;
        let calls = tokio::fs::read_to_string(&log).await.unwrap();
        assert_eq!(calls.lines().filter(|c| c.contains(" --oom-score-adj 1000 ")).count(), 2, "{calls}");
        tokio::fs::remove_dir_all(log.parent().unwrap()).await.unwrap();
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
    fn ranges_are_small_distinct_and_never_a_home_network() {
        let all: Vec<String> = ranges("m-app-x").collect();
        assert_eq!(all.len(), 128);
        assert_eq!(all.iter().collect::<std::collections::HashSet<_>>().len(), all.len());
        for name in (0..500).map(|i| format!("m-step-{i}")) {
            for range in ranges(&name) {
                let (address, size) = range.split_once('/').unwrap();
                let at: std::net::Ipv4Addr = address.parse().unwrap();
                // Each begins on a border of its size, so two different ones share no address.
                assert!(at.is_private() && size == "27" && at.octets()[3].is_multiple_of(32), "{range}");
                assert!(!["192.168.0.", "192.168.1.", "10.0.0."].iter().any(|home| address.starts_with(home)), "{range}");
            }
        }
    }

    /// A stand-in that refuses a range it has given out or finds in the file `taken`, as Docker does.
    async fn networks(test: &str, taken: &[String], refusal: &str) -> (Docker, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("mandalia-net-{test}-{}", std::process::id()));
        tokio::fs::create_dir_all(&dir).await.unwrap();
        let (script, file) = (dir.join("docker.sh"), dir.join("taken"));
        tokio::fs::write(&file, taken.iter().map(|r| format!("{r}\n")).collect::<String>()).await.unwrap();
        let text = format!(
            "[ \"$2\" = create ] || exit 1\nwhile [ \"$1\" != --subnet ]; do shift; done\nif grep -qx \"$2\" '{f}'; then echo '{refusal}' >&2; exit 1; fi\necho \"$2\" >> '{f}'\n",
            f = file.display()
        );
        tokio::fs::write(&script, text).await.unwrap();
        (docker(&["sh", script.to_str().unwrap()]), file)
    }

    async fn given(file: &std::path::Path) -> Vec<String> {
        tokio::fs::read_to_string(file).await.unwrap().lines().map(str::to_owned).collect()
    }

    const OVERLAP: &str = "Error response from daemon: invalid pool request: Pool overlaps with other one on this address space";

    #[tokio::test]
    async fn a_range_that_is_taken_is_skipped_for_the_next() {
        let first: Vec<String> = ranges("m-app-x").take(3).collect();
        let (d, file) = networks("next", &first[..2], OVERLAP).await;
        d.network("m-app-x", true, &[]).await.unwrap();
        assert_eq!(given(&file).await, first);
        tokio::fs::remove_dir_all(file.parent().unwrap()).await.unwrap();
    }

    #[tokio::test]
    async fn several_hundred_networks_fit() {
        let (d, file) = networks("many", &[], OVERLAP).await;
        for i in 0..400 {
            d.network(&format!("m-step-{i}"), true, &[]).await.unwrap();
        }
        let all = given(&file).await;
        assert_eq!((all.len(), all.iter().collect::<std::collections::HashSet<_>>().len()), (400, 400));
        tokio::fs::remove_dir_all(file.parent().unwrap()).await.unwrap();
    }

    #[tokio::test]
    async fn when_no_network_can_be_made_it_says_why() {
        let all: Vec<String> = ranges("m-app-x").collect();
        let (d, file) = networks("full", &all, OVERLAP).await;
        assert_eq!(d.network("m-app-x", true, &[]).await.unwrap_err().to_string(), NO_RANGE);
        // Any other refusal is passed on at once.
        let (d, other) = networks("other", &all, "permission denied").await;
        assert!(d.network("m-app-x", true, &[]).await.unwrap_err().to_string().ends_with("permission denied"));
        for f in [file, other] {
            tokio::fs::remove_dir_all(f.parent().unwrap()).await.unwrap();
        }
    }

    #[tokio::test]
    async fn closing_frees_the_network_and_its_range() {
        let (d, log) = stand_in("close", "nothing").await;
        d.close("m-app-x", "m-engine").await;
        let calls = tokio::fs::read_to_string(&log).await.unwrap();
        assert_eq!(calls, "rm -f m-app-x\nnetwork inspect m-app-x --format {{range .Containers}}{{println .Name}}{{end}}\nnetwork disconnect -f m-app-x m-engine\nnetwork rm m-app-x\n");
        tokio::fs::remove_dir_all(log.parent().unwrap()).await.unwrap();
    }

    #[tokio::test]
    async fn closing_an_app_gives_up_its_network_while_a_job_is_on_it() {
        let (d, log) = stand_in("job", "nothing").await;
        let dir = log.parent().unwrap().to_owned();
        let on = dir.join("on");
        // As Docker does: a network with a container on it is not removed. `theirs` is not ours.
        let script = format!(
            r#"echo "$*" >> '{log}'
case "$*" in
"network inspect "*) cat '{on}' ;;
"container inspect theirs "*) echo another ;;
"container inspect "*) echo m ;;
"network disconnect "*) grep -vx "$5" '{on}' > '{on}.left'; mv '{on}.left' '{on}' ;;
"network rm "*) if [ -s '{on}' ]; then echo 'network has active endpoints' >&2; exit 1; fi; rm '{on}' ;;
esac
"#,
            log = log.display(),
            on = on.display()
        );
        tokio::fs::write(dir.join("docker.sh"), script).await.unwrap();
        tokio::fs::write(&on, "m-engine\nm-job-7\n").await.unwrap();
        d.close("m-app-x", "m-engine").await;
        assert!(!on.exists(), "the network is still there");
        // Someone else's container stays on it, and so does the network.
        tokio::fs::write(&on, "m-engine\ntheirs\n").await.unwrap();
        d.close("m-app-x", "m-engine").await;
        assert_eq!(tokio::fs::read_to_string(&on).await.unwrap(), "theirs\n");
        tokio::fs::remove_dir_all(dir).await.unwrap();
    }

    #[test]
    fn what_a_container_holds_is_read_from_its_labels() {
        let held = |l| seen(l).map(|s| (s.running, s.holds));
        assert_eq!(held("a\trunning\t6\t12"), Some((true, (6, 12))));
        assert_eq!(held("a\texited\t\t"), Some((false, (0, 0))));
    }
}
