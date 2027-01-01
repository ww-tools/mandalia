//! The image with a product's tools. Every container of a product gets it from `equip`.
use crate::docker::Spec;
use crate::manifest::Tools;
use crate::run::tail;
use crate::{Engine, locked};
use anyhow::{Result, bail};
use domain::AttemptState;
use domain::tools::Language;
use sha2::{Digest, Sha256};
use std::collections::{BTreeSet, HashSet};
use std::fmt::Write;
use std::time::Duration;
use store::Attempt;

/// Fetching and unpacking several languages on a slow connection.
const MAKING: Duration = Duration::from_secs(3600);
/// Printed by the Dockerfile before the name of a package that Debian does not have.
const NO_PACKAGE: &str = "NO-SUCH-PACKAGE";
/// What Python's official image needs of Debian.
const PYTHON_NEEDS: &str = "libbz2-1.0 libexpat1 libffi8 libgdbm6t64 liblzma5 libncursesw6 libreadline8t64 libsqlite3-0 libssl3t64 libuuid1 libzstd1 netbase tzdata zlib1g";
/// Maven does not read HTTPS_PROXY.
const MAVEN_PROXY: &str = "<settings><proxies><proxy><protocol>https</protocol><host>relay</host><port>3128</port></proxy></proxies></settings>";

/// A version or a package that does not exist: the builder's to change, and never a failed try.
#[derive(Debug)]
pub(crate) struct NoSuchTool(pub String);

impl std::fmt::Display for NoSuchTool {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for NoSuchTool {}

/// The official image a language is taken from, and where that is from.
fn official(l: Language, version: &str) -> Option<String> {
    Some(match l {
        Language::Python => format!("python:{version}-slim-trixie"),
        Language::Rust => format!("rust:{version}-slim-trixie"),
        Language::Go => format!("golang:{version}-trixie"),
        Language::Java => format!("sapmachine:{version}"),
        Language::C => return None,
    })
}

/// The whole recipe, written by mandalia alone: a product gives only names that were checked.
fn dockerfile(tools: &Tools, step: &str, installation: &str) -> String {
    let Tools::Named { packages, .. } = tools else { return String::new() };
    let (mut stages, mut copies) = (String::new(), String::new());
    let mut needs: BTreeSet<&str> = BTreeSet::new();
    let mut env = vec!["PATH=/opt/cargo/bin:/usr/local/go/bin:/opt/java/bin:/opt/maven/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin"];
    for (l, version) in tools.languages() {
        if let Some(from) = official(l, version) {
            let _ = writeln!(stages, "FROM {from} AS {}", l.key());
        }
        match l {
            Language::Python => {
                needs.extend(PYTHON_NEEDS.split(' '));
                copies.push_str("COPY --from=python /usr/local /usr/local\nRUN ldconfig\n");
                // Both places of the product, as it is built and as it runs: a virtual environment keeps one.
                env.extend(["PYTHONPATH=/workspace/.python-packages:/app/.python-packages", "PIP_NO_DEPS=1", "PIP_DISABLE_PIP_VERSION_CHECK=1"]);
            }
            Language::Rust => {
                stages.push_str("RUN rustup component add clippy rustfmt\n");
                needs.extend(["gcc", "libc6-dev"]);
                copies.push_str("COPY --from=rust /usr/local/rustup /opt/rustup\nCOPY --from=rust --chown=1000:1000 /usr/local/cargo /opt/cargo\n");
                env.extend(["RUSTUP_HOME=/opt/rustup", "CARGO_HOME=/opt/cargo"]);
            }
            Language::Go => {
                needs.extend(["gcc", "libc6-dev"]);
                copies.push_str("COPY --from=go /usr/local/go /usr/local/go\n");
                env.extend(["GOTOOLCHAIN=local", "GOFLAGS=-modcacherw"]);
            }
            Language::Java => {
                // Wherever that image keeps it.
                stages.push_str("RUN cp -rL \"$JAVA_HOME\" /jdk\nFROM maven:3.9.9 AS maven\n");
                copies.push_str("COPY --from=java /jdk /opt/java\nCOPY --from=maven /usr/share/maven /opt/maven\n");
                let _ = writeln!(copies, "RUN mkdir -p /opt/mandalia && echo '{MAVEN_PROXY}' > /opt/mandalia/maven.xml");
                env.push("JAVA_HOME=/opt/java");
            }
            Language::C => needs.extend(["g++", "gcc", "libc6-dev", "make"]),
        }
    }
    let asked = packages.iter().map(String::as_str).collect::<Vec<_>>().join(" ");
    needs.extend(packages.iter().map(String::as_str));
    let mut out = format!("{stages}FROM {step}\nUSER 0\n");
    if !needs.is_empty() {
        let all = needs.into_iter().collect::<Vec<_>>().join(" ");
        // A list that could not be fetched must not read as a package that does not exist.
        let _ = write!(out, "RUN apt-get update -o APT::Update::Error-Mode=any");
        if !asked.is_empty() {
            let _ = write!(out, " \\\n && for p in {asked}; do apt-cache show \"$p\" 2>/dev/null | grep -qxF \"Package: $p\" || {{ echo \"{NO_PACKAGE} $p\"; exit 1; }}; done");
        }
        let _ = writeln!(out, " \\\n && apt-get install -y --no-install-recommends --no-remove -o APT::Cmd::Pattern-Only=true {all} \\\n && rm -rf /var/lib/apt/lists/*");
    }
    let _ = write!(out, "{copies}ENV {}\nLABEL mandalia.name=\"{installation}\" mandalia.kind=\"tools\"\nUSER 1000\n", env.join(" "));
    out
}

/// The same set and step image give one name; so a changed recipe gives a new one too.
fn image_name(tools: &Tools, step: &str, installation: &str) -> String {
    let fixed = match tools {
        Tools::Web => return step.to_owned(),
        Tools::Rust => "rust",
        Tools::RustMl => "rust-ml",
        Tools::Named { .. } => {
            let hash: String = Sha256::digest(dockerfile(tools, step, installation)).iter().take(8).map(|b| format!("{b:02x}")).collect();
            return format!("{installation}-tools:{hash}");
        }
    };
    match step.split_once(':') {
        Some((name, version)) => format!("{name}-{fixed}:{version}"),
        None => format!("{step}-{fixed}"),
    }
}

/// What the build said, when it was that something does not exist.
fn not_there(tools: &Tools, said: &str) -> Option<String> {
    for (l, version) in tools.languages() {
        let Some(from) = official(l, version) else { continue };
        if said.lines().any(|line| line.contains(&from) && (line.contains(&format!("{from}: not found")) || line.contains("manifest unknown") || line.contains(&format!("{from} not found")))) {
            return Some(format!("There is no {} {version}: no official image of it for this system. Name a version that exists in mandalia.json.", l.name()));
        }
    }
    let Tools::Named { packages, .. } = tools else { return None };
    let missing = packages.iter().find(|p| said.lines().any(|line| line.ends_with(&format!("{NO_PACKAGE} {p}"))))?;
    Some(format!("Debian has no package called {missing}. Name one that exists in mandalia.json."))
}

/// Where a step keeps what it fetched, apart for each product, so that the checks find it again.
fn step_env(tools: &Tools, product: i64) -> Vec<(String, String)> {
    let at = |what: &str| format!("/cache/tools/{product}/{what}");
    let mut env = vec![];
    for (l, _) in tools.languages() {
        match l {
            Language::Python => env.push(("PIP_CACHE_DIR", at("pip"))),
            Language::Rust => env.push(("CARGO_HOME", at("cargo"))),
            Language::Go => env.extend([("GOPATH", at("go")), ("GOCACHE", at("go-build"))]),
            Language::Java => env.push(("MAVEN_ARGS", format!("-s /opt/mandalia/maven.xml -Dmaven.repo.local={}", at("m2")))),
            Language::C => {}
        }
    }
    env.into_iter().map(|(k, v)| (k.to_owned(), v)).collect()
}

/// The images of tools that nothing needs.
fn unused(there: Vec<String>, needed: &HashSet<String>) -> Vec<String> {
    there.into_iter().filter(|i| !needed.contains(i)).collect()
}

impl Engine {
    pub(crate) fn image_of(&self, tools: &Tools) -> String {
        image_name(tools, &self.config.step_image, &self.config.name)
    }

    /// Makes the image when it is first needed, once however many wait. The step that waited for
    /// it has its whole time still ahead.
    pub(crate) async fn made(&self, tools: &Tools, a: Option<&Attempt>) -> Result<String> {
        let image = self.image_of(tools);
        if *tools == Tools::Web || self.docker.has_image(&image).await? {
            return Ok(image);
        }
        if !matches!(tools, Tools::Named { .. }) {
            bail!(
                "This product needs {} not on this computer. That is not part of the download: it is made when mandalia is built from its code on this computer.",
                match tools {
                    Tools::Rust => "Rust, which is",
                    Tools::Web | Tools::RustMl | Tools::Named { .. } => "Rust, Python and PyTorch, which are",
                }
            );
        }
        if let Some(a) = a {
            let text = format!("Adding its tools ({}). This is done once and can take several minutes.", tools.words());
            self.store.progress(a.id, &text).await?;
            self.tell("attempt", Some(a.product_id), a.plan_id.or(a.ticket_id));
        }
        let one = locked(&self.making).entry(image.clone()).or_default().clone();
        // Holds why it can never be made, once that is known.
        let mut never = one.lock().await;
        if never.is_none() && !self.docker.has_image(&image).await? {
            let o = self.docker.build(&image, &dockerfile(tools, &self.config.step_image, &self.config.name), MAKING).await?;
            if !o.ok {
                let said = o.stdout + &o.stderr;
                *never = not_there(tools, &said);
                if never.is_none() {
                    bail!("Its tools ({}) could not be added: {}", tools.words(), tail(said.trim(), 600));
                }
            }
        }
        if let Some(why) = never.clone() {
            return Err(NoSuchTool(why).into());
        }
        if let Some(a) = a {
            anyhow::ensure!(self.store.restart_clock(a.id).await?.state == AttemptState::Running, "It was stopped.");
        }
        Ok(image)
    }

    /// Gives a container the image of these tools. A step also gets where to keep what it fetches,
    /// and is noted, so that the relay lets it reach their registries.
    pub(crate) async fn equip(&self, s: &mut Spec, tools: &Tools, a: Option<&Attempt>) -> Result<()> {
        s.image = self.made(tools, a).await?;
        if let Some(a) = a.filter(|_| s.kind == "step") {
            s.env.extend(step_env(tools, a.product_id));
            self.note_tools(a.id, tools);
        }
        Ok(())
    }

    pub(crate) fn note_tools(&self, attempt: i64, tools: &Tools) {
        locked(&self.equipped).insert(attempt, tools.clone());
    }

    /// The tools a Claude step works with: those of the ticket's own work when it has some, so that
    /// a ticket can use what it added, and otherwise those of main.
    pub(crate) async fn tools_of(&self, a: &Attempt) -> Result<Tools> {
        let p = self.store.product_by_id(a.product_id).await?;
        if p.main_commit.is_none() {
            return Ok(Tools::Web);
        }
        if let Some(t) = a.ticket_id
            && let Some(commit) = self.store.ticket(t).await?.branch_commit
            && let Ok(m) = self.manifest(&p, &commit).await
        {
            return Ok(m.tools);
        }
        Ok(self.manifest(&p, "main").await?.tools)
    }

    /// Equips a Claude step. What does not exist does not keep the builder from being told: the
    /// step then has main's tools, or the ordinary ones, and the text to add to its brief.
    pub(crate) async fn equip_claude(&self, s: &mut Spec, a: &Attempt) -> Result<Option<String>> {
        let Err(why) = self.equip(s, &self.tools_of(a).await?, Some(a)).await else { return Ok(None) };
        let Some(no) = why.downcast_ref::<NoSuchTool>() else { return Err(why) };
        let p = self.store.product_by_id(a.product_id).await?;
        let main = self.manifest(&p, "main").await?.tools;
        if self.equip(s, &main, Some(a)).await.is_err() {
            self.equip(s, &Tools::Web, Some(a)).await?;
        }
        Ok(Some(format!("\n## A tool this product names does not exist\n{no} Until then this step does not have the new tools.\n")))
    }

    /// Removes the images of tools that no commit in `needed` asks for.
    pub(crate) async fn remove_unused_tools(&self, needed: &HashSet<String>) -> Result<()> {
        for image in unused(self.docker.images_of_tools().await?, needed) {
            self.docker.remove_image(&image).await;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::docker::Docker;

    fn tools(json: &str) -> Tools {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn the_fixed_sets_of_tools_give_the_images_they_did() {
        for (set, image) in [(Tools::Web, "mandalia/step:1"), (Tools::Rust, "mandalia/step-rust:1"), (Tools::RustMl, "mandalia/step-rust-ml:1")] {
            assert_eq!(image_name(&set, "mandalia/step:1", "mandalia"), image);
            assert_eq!((set.registries(), step_env(&set, 1)), (vec![], vec![]));
        }
        assert_eq!(image_name(&Tools::Rust, "step", "m"), "step-rust");
    }

    #[test]
    fn one_set_of_tools_is_one_image() {
        let a = tools(r#"{"languages":{"python":"3.13.11","go":"1.25.5"},"packages":["ffmpeg","jq"]}"#);
        let b = tools(r#"{"packages":["jq","ffmpeg","jq"],"languages":{"go":"1.25.5","python":"3.13.11"}}"#);
        let name = |t: &Tools, step: &str| image_name(t, step, "m");
        assert_eq!(name(&a, "step:1"), name(&b, "step:1"));
        assert!(name(&a, "step:1").starts_with("m-tools:"));
        assert_ne!(name(&a, "step:1"), name(&a, "step:2"));
        assert_ne!(name(&a, "step:1"), name(&tools(r#"{"languages":{"python":"3.13.11","go":"1.25.5"},"packages":["ffmpeg"]}"#), "step:1"));

        let text = dockerfile(&a, "mandalia/step:1", "m");
        for part in ["FROM python:3.13.11-slim-trixie AS python\n", "FROM golang:1.25.5-trixie AS go\n", "FROM mandalia/step:1\n", "for p in ffmpeg jq; do", "LABEL mandalia.name=\"m\""] {
            assert!(text.contains(part), "{part}: {text}");
        }
        assert!(text.ends_with("USER 1000\n"));
        let java = dockerfile(&tools(r#"{"languages":{"java":"21.0.5","rust":"1.92.0","c":"14"}}"#), "s", "m");
        for part in ["FROM sapmachine:21.0.5 AS java", "maven.xml", "rust:1.92.0-slim-trixie", " g++ gcc libc6-dev make "] {
            assert!(java.contains(part), "{part}: {java}");
        }
        assert!(!java.contains("for p in"));
    }

    #[test]
    fn a_step_reaches_only_the_registries_of_its_languages() {
        let python = tools(r#"{"languages":{"python":"3.13.11"},"packages":["ffmpeg"]}"#);
        assert_eq!(python.registries(), ["pypi.org", "files.pythonhosted.org"]);
        let others = tools(r#"{"languages":{"rust":"1.92.0","go":"1.25.5","java":"21.0.5","c":"14"}}"#);
        assert_eq!(others.registries(), ["proxy.golang.org", "repo.maven.apache.org", "index.crates.io", "static.crates.io"]);
        assert!(tools(r#"{"packages":["ffmpeg"]}"#).registries().is_empty());
        // What the relay lets through for a step that was told of them.
        let at = "172.20.0.2".parse().unwrap();
        let table = crate::relay::Table::from([(at, python.registries().into_iter().map(str::to_owned).collect())]);
        let asks = |host: &str| crate::relay::allowed(&table, at, &format!("CONNECT {host}:443 HTTP/1.1")).is_ok();
        assert!(asks("pypi.org") && asks("files.pythonhosted.org") && asks("registry.npmjs.org"));
        assert!(!asks("index.crates.io") && !asks("proxy.golang.org") && !asks("repo.maven.apache.org") && !asks("deb.debian.org"));
        assert_eq!(step_env(&python, 7), [("PIP_CACHE_DIR".to_owned(), "/cache/tools/7/pip".to_owned())]);
    }

    #[test]
    fn what_does_not_exist_is_told_from_trouble() {
        let t = tools(r#"{"languages":{"python":"3.99.0"},"packages":["nope"]}"#);
        let no = |said: &str| not_there(&t, said).unwrap_or_default();
        assert!(no("ERROR: failed to solve: python:3.99.0-slim-trixie: docker.io/library/python:3.99.0-slim-trixie: not found").contains("no Python 3.99.0"));
        assert!(no("manifest for python:3.99.0-slim-trixie not found: manifest unknown").contains("no Python 3.99.0"));
        assert!(no("#7 1.2 NO-SUCH-PACKAGE nope").contains("package called nope"));
        for trouble in [
            "failed to resolve source metadata for docker.io/library/python:3.99.0-slim-trixie: dial tcp: no such host",
            "no space left on device",
            "process \"/bin/sh -c for p in nope; do echo \\\"NO-SUCH-PACKAGE $p\\\"\" did not complete",
        ] {
            assert_eq!(no(trouble), "", "{trouble}");
        }
    }

    /// A stand-in for docker: it lists two images of tools and notes every call.
    #[tokio::test]
    async fn only_unused_images_of_tools_are_removed() {
        let dir = std::env::temp_dir().join(format!("mandalia-tools-{}", std::process::id()));
        tokio::fs::create_dir_all(&dir).await.unwrap();
        let (script, log) = (dir.join("docker.sh"), dir.join("calls"));
        let text = format!("echo \"$*\" >> '{}'\n[ \"$1 $2\" != 'image ls' ] || printf 'm-tools:used\\nm-tools:old\\n'\n", log.display());
        tokio::fs::write(&script, text).await.unwrap();
        let docker = Docker { name: "m".into(), program: vec!["sh".into(), script.to_str().unwrap().into()] };
        let there = docker.images_of_tools().await.unwrap();
        let old = unused(there, &HashSet::from(["m-tools:used".to_owned(), "mandalia/step:1".to_owned()]));
        assert_eq!(old, ["m-tools:old"]);
        for image in &old {
            docker.remove_image(image).await;
        }
        let calls = tokio::fs::read_to_string(&log).await.unwrap();
        // Only those of this installation that were made this way are ever listed.
        assert_eq!(calls, "image ls --filter label=mandalia.name=m --filter label=mandalia.kind=tools --format {{.Repository}}:{{.Tag}}\nimage rm m-tools:old\n");
        tokio::fs::remove_dir_all(dir).await.unwrap();
    }
}
