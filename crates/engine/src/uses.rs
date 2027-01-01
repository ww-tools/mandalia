//! One product using another. The engine is on every product's network already and passes the
//! requests on, so no two products share a network: the used one gets no way to the other.
use crate::git::{self, must};
use crate::manifest::PORT;
use crate::{Engine, docker::Spec, locked, run::tail, steps::own};
use anyhow::Result;
use domain::uses::{names, refusal, variable};
use domain::*;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::{net::IpAddr, time::Duration};
use store::{Attempt, Product};
use tokio::fs;

/// A used product is reached on the engine at this port plus its number. With no number, for a
/// product that is not there, that is this port itself.
const PORTS: u16 = 20_000;

/// The most a used product's docs may hold, in one file and in all.
const DOC_BYTES: u64 = 1_000_000;
const DOCS_BYTES: u64 = 5_000_000;

fn port(product: i64) -> u16 {
    PORTS.saturating_add(u16::try_from(product).unwrap_or(0))
}

/// Which containers there are, as far as passing requests on goes.
#[derive(Default)]
pub(crate) struct Containers {
    /// Counts the starts, so that a list read while one went on is not kept.
    changes: u64,
    starting: u32,
    known: Option<Arc<HashMap<IpAddr, Container>>>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Container {
    name: String,
    kind: String,
    /// The numbers of the products it may reach.
    uses: Vec<i64>,
    /// The attempt it works for, when it is a step.
    attempt: Option<i64>,
}

const SEEN: &str = "{{.Name}}\t{{index .Config.Labels \"mandalia.kind\"}}\t{{index .Config.Labels \"mandalia.uses\"}}\t{{index .Config.Labels \"mandalia.attempt\"}}\t{{range .NetworkSettings.Networks}}{{.IPAddress}} {{end}}";

/// Reads lines of `SEEN`. What has no kind is mandalia's own, not a product's.
fn containers(lines: &str) -> HashMap<IpAddr, Container> {
    let mut all = HashMap::new();
    for line in lines.lines() {
        let mut w = line.split('\t');
        let (Some(name), Some(kind), Some(uses), Some(attempt), Some(addresses)) = (w.next(), w.next(), w.next(), w.next(), w.next()) else { continue };
        if !matches!(kind, "app" | "job" | "step" | "beside") {
            continue;
        }
        let c = Container { name: name.trim_start_matches('/').into(), kind: kind.into(), uses: uses.split(',').filter_map(|u| u.parse().ok()).collect(), attempt: attempt.parse().ok() };
        all.extend(addresses.split_whitespace().filter_map(|a| a.parse().ok()).map(|a| (a, c.clone())));
    }
    all
}

#[derive(Debug, PartialEq)]
enum Reach {
    Not,
    /// The used product itself.
    App,
    /// The one that runs beside the step of this attempt.
    Beside(i64),
}

/// Who may reach the product `target`: only a container that was started as one that uses it.
fn reach(from: Option<&Container>, target: i64) -> Reach {
    match from {
        Some(c) if c.kind != "beside" && c.uses.contains(&target) => match (c.kind.as_str(), c.attempt) {
            ("step", Some(a)) => Reach::Beside(a),
            ("app" | "job", _) => Reach::App,
            _ => Reach::Not,
        },
        _ => Reach::Not,
    }
}

/// Where a request is passed on to.
#[derive(Debug)]
pub struct Way {
    /// The container and its port.
    pub to: String,
    /// The name the used product sees itself asked under.
    pub host: String,
}

/// Why it is not passed on, for the one who asked.
#[derive(Debug)]
pub struct Closed {
    pub status: u16,
    pub code: &'static str,
    pub message: String,
}

fn closed(status: u16, code: &'static str, message: impl Into<String>) -> Closed {
    Closed { status, code, message: message.into() }
}

impl Engine {
    /// Every container of a product, by its address.
    async fn containers(&self) -> Result<Arc<HashMap<IpAddr, Container>>> {
        let before = {
            let c = locked(&self.containers);
            match &c.known {
                Some(known) if c.starting == 0 => return Ok(known.clone()),
                _ => c.changes,
            }
        };
        let filter = format!("label=mandalia.name={}", self.config.name);
        let ids = self.docker.call(&["ps", "-q", "--filter", &filter], Duration::from_secs(30)).await?;
        anyhow::ensure!(ids.ok, "docker ps: {}", ids.stderr.trim());
        let mut args = vec!["inspect", "--format", SEEN];
        args.extend(ids.stdout.split_whitespace());
        // One that ended in this moment makes docker complain, and the others are still listed.
        let out = self.docker.call(&args, Duration::from_secs(30)).await?;
        let found = Arc::new(containers(&out.stdout));
        let mut c = locked(&self.containers);
        if out.ok && c.starting == 0 && c.changes == before {
            c.known = Some(found.clone());
        }
        Ok(found)
    }

    fn containers_change(&self, starting: bool) {
        let mut c = locked(&self.containers);
        c.changes += 1;
        c.starting = if starting { c.starting + 1 } else { c.starting.saturating_sub(1) };
        c.known = None;
    }

    /// Runs a start of a product's container, so that what is known about addresses stays right.
    pub(crate) async fn starting_one<T>(&self, start: impl Future<Output = Result<T>>) -> Result<T> {
        self.containers_change(true);
        let r = start.await;
        self.containers_change(false);
        r
    }

    /// Whether this address is a product's container, which may not open other products by name.
    pub async fn is_a_product(&self, from: IpAddr) -> Result<bool> {
        Ok(self.containers().await?.contains_key(&from))
    }

    /// Where a request from `from` to the used product `target` goes.
    pub async fn way(&self, from: IpAddr, target: i64) -> Result<Way, Closed> {
        let failed = |e: anyhow::Error| closed(503, "not_known", format!("mandalia could not pass this on: {e:#}"));
        let all = self.containers().await.map_err(failed)?;
        let reach = reach(all.get(&from), target);
        if reach == Reach::Not {
            return Err(closed(403, "not_used", "This product may not reach that one."));
        }
        let Ok(p) = self.store.product_by_id(target).await else { return Err(closed(503, "used_gone", "The product this one uses is not there any more.")) };
        let host = format!("{}.localhost:{}", p.slug, self.config.port);
        if let Reach::Beside(attempt) = reach {
            let name = self.beside_name(attempt, p.id);
            if !all.values().any(|c| c.name == name) {
                return Err(closed(503, "used_not_built", format!("{} has no released version here, so it does not run beside this step.", p.name)));
            }
            return Ok(Way { to: format!("{name}:{PORT}"), host });
        }
        let not = match p.run_state {
            RunState::Running => return Ok(Way { to: format!("{}:{PORT}", self.app_name(&p)), host }),
            RunState::Starting => ("used_starting", "is starting. Try again in a moment."),
            RunState::New => ("used_not_built", "is not finished yet."),
            RunState::Stopped => ("used_stopped", "is stopped. Start it from mandalia."),
            RunState::Broken => ("used_broken", "keeps stopping. mandalia has made a ticket to repair it."),
        };
        Err(closed(503, not.0, format!("{} {}", p.name, not.1)))
    }

    /// Asks for a way in to each of these numbers to be opened.
    fn open_ways(&self, products: impl IntoIterator<Item = i64>) {
        self.ways.send_if_modified(|open| {
            let before = open.len();
            open.extend(products.into_iter().map(port));
            open.len() != before
        });
    }

    /// The ports on which used products are to be reached. Whoever serves them follows this.
    pub fn ways(&self) -> tokio::sync::watch::Receiver<BTreeSet<u16>> {
        self.ways.subscribe()
    }

    /// The number a port stands for.
    pub fn way_of(at: u16) -> i64 {
        i64::from(at.saturating_sub(PORTS))
    }

    /// The products of these short names. One that is not there is left out.
    async fn named(&self, slugs: &[String]) -> Result<Vec<Product>> {
        let mut found = vec![];
        for slug in slugs {
            found.extend(self.store.product_by_slug(slug).await?);
        }
        Ok(found)
    }

    /// What a container that uses these is told: their addresses, and the label that lets it.
    async fn told_of(&self, s: &mut Spec, uses: &[String], label: bool) -> Result<()> {
        if uses.is_empty() {
            return Ok(());
        }
        let mut ids = vec![];
        for slug in uses {
            let used = self.store.product_by_slug(slug).await?;
            let id = used.as_ref().map_or(0, |p| p.id);
            // Its code may know the used one by an older name or by a newer one: it is told all.
            for name in used.iter().flat_map(Product::slugs).chain([slug.as_str()]) {
                s.env.push((variable(name), format!("http://engine:{}", port(id))));
            }
            ids.push(id);
        }
        if label {
            s.labels.push(("uses".into(), ids.iter().map(i64::to_string).collect::<Vec<_>>().join(",")));
            self.open_ways(ids);
        }
        Ok(())
    }

    /// As `told_of`, for the app and the timed jobs of a released product.
    pub(crate) async fn give_ways(&self, s: &mut Spec, uses: &[String]) -> Result<()> {
        self.told_of(s, uses, true).await
    }

    /// After a start of the engine: joins it to the steps that use products and opens the ways that
    /// running containers were told of.
    pub(crate) async fn rejoin_steps(&self) -> Result<()> {
        let engine = format!("{}-engine", self.config.name);
        for c in self.containers().await?.values() {
            self.open_ways(c.uses.iter().copied());
            // Their networks have their names.
            if (c.kind == "beside" || (c.kind == "step" && !c.uses.is_empty()))
                && let Err(why) = self.docker.join(&c.name, &engine, "engine").await
            {
                eprintln!("{}: {why:#}", c.name);
            }
        }
        Ok(())
    }

    // ---- what there is ---------------------------------------------------------------------

    /// What a product uses, at one of its versions. Nothing when that cannot be read.
    pub(crate) async fn uses_at(&self, p: &Product, commit: Option<&str>) -> Vec<String> {
        let Some(commit) = commit else { return vec![] };
        self.manifest(p, commit).await.map(|m| m.uses).unwrap_or_default()
    }

    /// Why this product may not use these, with every other product as it stands at main.
    pub(crate) async fn uses_refusal(&self, slug: &str, kind: ProductKind, uses: &[String]) -> Result<Option<String>> {
        if uses.is_empty() {
            return Ok(None);
        }
        let products = self.store.products().await?;
        // Each by the short name it has now, whichever a `mandalia.json` calls it.
        let now = |name: &str| products.iter().find(|c| c.product.slugs().any(|s| s == name)).map_or(name, |c| &c.product.slug).to_owned();
        let mut all = BTreeMap::new();
        for c in &products {
            let p = &c.product;
            all.insert(p.slug.clone(), self.uses_at(p, p.main_commit.as_deref()).await.iter().map(|u| now(u)).collect());
        }
        Ok(refusal(&now(slug), kind, &uses.iter().map(|u| now(u)).collect::<Vec<_>>(), &all))
    }

    /// The products whose running version uses this one.
    pub async fn users_of(&self, used: &Product) -> Result<Vec<String>> {
        let mut names = vec![];
        for c in self.store.products_as_shown().await? {
            let p = c.product;
            if p.id != used.id && self.uses_at(&p, p.released_commit.as_deref()).await.iter().any(|u| used.slugs().any(|s| s == u)) {
                names.push(p.name);
            }
        }
        Ok(names)
    }

    /// Starts a product and, before it, those it uses. One of those that does not start does not
    /// keep this one from starting: its address says what is wrong.
    pub async fn start_with_used(&self, p: &Product) -> Result<()> {
        // Every used product once, each after the ones that led to it.
        let (mut found, mut seen): (Vec<Product>, HashSet<i64>) = (vec![p.clone()], HashSet::from([p.id]));
        let mut next = 0;
        while next < found.len() {
            let at = found[next].clone();
            let uses = self.uses_at(&at, at.released_commit.as_deref()).await;
            found.extend(self.named(&uses).await?.into_iter().filter(|u| seen.insert(u.id)));
            next += 1;
        }
        for used in found.iter().skip(1).rev().filter(|u| u.released_commit.is_some()) {
            if !matches!(used.run_state, RunState::Running | RunState::Starting)
                && let Err(why) = self.start_product(used).await
            {
                eprintln!("{}: {why:#}", used.name);
            }
        }
        self.start_product(p).await
    }

    /// The released versions of these, which what was checked beside them depends on.
    pub(crate) async fn used_versions(&self, uses: &[String]) -> Result<String> {
        let mut all = String::new();
        for p in self.named(uses).await? {
            all.push_str(&format!(" {}@{}", p.home(), p.released_commit.as_deref().unwrap_or("-")));
        }
        Ok(all)
    }

    // ---- beside a step ---------------------------------------------------------------------

    fn beside_name(&self, attempt: i64, product: i64) -> String {
        format!("{}-beside-{attempt}-{product}", self.config.name)
    }

    /// Runs the released version of each used product beside a step, each with empty data, and
    /// tells the step where they are. `Some` says why one did not start, which is not the work's
    /// fault. The step's own network is made when it has none.
    pub(crate) async fn start_beside(&self, a: &Attempt, step: &mut Spec, uses: &[String]) -> Result<Option<String>> {
        if uses.is_empty() {
            return Ok(None);
        }
        let engine = format!("{}-engine", self.config.name);
        if step.network.is_none() {
            // What an earlier part of this step was on may still reach the registry.
            self.docker.drop_network(&step.name, &[&format!("{}-relay", self.config.name), &engine]).await;
        }
        self.docker.network(&step.name, true, &[(&engine, "engine")]).await?;
        step.network = Some(step.name.clone());
        for (k, v) in &mut step.env {
            if k == "NO_PROXY" {
                v.push_str(",engine");
            }
        }
        self.told_of(step, uses, true).await?;
        for p in self.named(uses).await? {
            let Some(commit) = &p.released_commit else { continue };
            if let Some(why) = self.start_one_beside(a, &p, commit).await? {
                return Ok(Some(format!("{}, which this product uses, does not start here. {why}", p.name)));
            }
        }
        self.recount().await?;
        Ok(None)
    }

    async fn start_one_beside(&self, a: &Attempt, p: &Product, commit: &str) -> Result<Option<String>> {
        let name = self.beside_name(a.id, p.id);
        self.docker.remove(&name).await;
        let tree = must(&self.repo(p.home()), &["rev-parse", &format!("{commit}^{{tree}}")]).await?;
        if !self.tree_dir(&tree).exists() {
            return Ok(Some("The built files of its released version are gone.".into()));
        }
        let m = self.manifest(p, commit).await?;
        let image = match self.made(&m.tools, None).await {
            Ok(image) => image,
            Err(why) => return Ok(Some(format!("{why:#}"))),
        };
        // Empty, and gone with the step's own folders.
        let data = format!("runs/{}/used-{}", a.id, p.id);
        let dir = self.config.data.join(&data);
        let _ = fs::remove_dir_all(&dir).await;
        fs::create_dir_all(&dir).await?;
        own(&dir).await?;
        self.docker.network(&name, true, &[(&format!("{}-engine", self.config.name), "engine")]).await?;
        let mut s = self.app_spec(p, &tree, &name);
        s.kind = "beside";
        s.image = image;
        s.network = Some(name.clone());
        s.mounts.truncate(1);
        s.mounts.push((format!("{}:{data}", self.volume("data")), "/data".into(), false));
        // Modest, and never the graphics card.
        (s.cpus, s.memory_gb) = (m.run.processors.unwrap_or(1).min(2), m.run.memory_gb.unwrap_or(1).min(2));
        s.labels.extend([("attempt".into(), a.id.to_string()), ("cpus".into(), s.cpus.to_string()), ("memory".into(), s.memory_gb.to_string())]);
        if m.run.graphics_card.is_some() {
            s.env.push(("GRAPHICS_CARD".into(), "0".into()));
        }
        // It is told where the ones it uses would be, and may not reach them: they do not run here.
        self.told_of(&mut s, &m.uses, false).await?;
        s.command = vec!["sh".into(), "-c".into(), format!("exec {}", m.run.command)];
        self.starting_one(self.docker.start(&s)).await?;
        if self.answers(&name, &m.run.health).await? {
            return Ok(None);
        }
        let said = self.docker.logs(&name, 30).await;
        Ok(Some(if said.trim().is_empty() { "It did not answer within 30 seconds.".into() } else { tail(&said, 1500).to_owned() }))
    }

    /// Removes what ran beside the step of this attempt.
    pub(crate) async fn drop_beside(&self, attempt: i64) {
        let start = format!("{}-beside-{attempt}-", self.config.name);
        let Ok(all) = self.docker.list("beside").await else { return };
        for c in all.into_iter().filter(|c| c.name.starts_with(&start)) {
            self.remove_beside(&c.name).await;
        }
    }

    pub(crate) async fn remove_beside(&self, name: &str) {
        self.docker.close(name, &format!("{}-engine", self.config.name)).await;
    }

    // ---- what a role is told ---------------------------------------------------------------

    /// Puts the docs of the other products under /in/uses/ and returns the part of the brief about
    /// them: those in `uses`, and those `text` names by short name, address variable or full name.
    /// `beside` is true for a step next to which the ones in `uses` run.
    pub(crate) async fn used_notes(&self, a: &Attempt, p: &Product, uses: &[String], text: &str, beside: bool) -> Result<String> {
        if p.kind != ProductKind::App {
            return Ok(String::new());
        }
        let on_main = self.uses_at(p, Some("main")).await;
        let mut others = self.named(uses).await?;
        for c in self.store.products().await? {
            let words: Vec<String> = c.product.slugs().flat_map(|s| [s.to_owned(), variable(s)]).chain([c.product.name.clone()]).collect();
            if names(text, &words) {
                others.push(c.product);
            }
        }
        let mut seen = HashSet::from([p.id]);
        let mut list = String::new();
        for o in others.into_iter().filter(|o| seen.insert(o.id)) {
            let among = |all: &[String]| o.slugs().any(|s| all.iter().any(|u| u == s));
            let docs = match &o.released_commit {
                Some(commit) => self.put_docs(a, &o, commit).await?,
                None => "It has no released version yet.".into(),
            };
            list.push_str(&format!("- {} (`{}`), reached at the address in `{}`. {docs}", o.name, o.slug, variable(&o.slug)));
            let runs = among(uses);
            if !among(&on_main) {
                list.push_str(&format!(" Main does not name it under \"uses\" yet: a ticket that needs it may add `{}` there in mandalia.json.", o.slug));
                if !runs {
                    list.push_str(" It runs beside a step only once main or the branch names it.");
                }
            }
            if beside && runs {
                list.push_str(if o.released_commit.is_some() {
                    " Its released version runs beside this step, with empty data."
                } else {
                    " So it does not run beside this step, and this step goes on without it."
                });
            }
            list.push('\n');
        }
        if list.is_empty() {
            return Ok(list);
        }
        if a.kind == StepKind::Build {
            list.push_str("Missing or thin docs of another product are not a question for the person: put what is missing in `discovered`, and build against what is there.\n");
        }
        Ok(format!("\n## Other products this one uses or names\n{list}"))
    }

    /// Puts the docs folder of `p` as it was at `commit` into /in/uses/<slug>/, plain files only and
    /// within the limits, and says for the brief where it is and what was left out.
    async fn put_docs(&self, a: &Attempt, p: &Product, commit: &str) -> Result<String> {
        let repo = self.repo(p.home());
        let listed = git::git(&repo, &["ls-tree", "-r", "-l", "-z", &format!("{commit}:docs")]).await?;
        if !listed.ok {
            return Ok("Its released version has no docs folder.".into());
        }
        let mut files: Vec<(&str, &str)> = listed.stdout.split_terminator('\0').filter_map(|l| l.split_once('\t')).collect();
        // The one to start with is the last to be squeezed out.
        files.sort_by_key(|(_, path)| (*path != "api.md", *path));
        let (mut entries, mut left, mut all, mut start) = (vec![], vec![], 0, "");
        for (about, path) in files {
            let [mode, _, object, size] = about.split_whitespace().collect::<Vec<_>>()[..] else { continue };
            let size = size.parse::<u64>().unwrap_or(0);
            let why = if !matches!(mode, "100644" | "100755") {
                "a link"
            } else if size > DOC_BYTES {
                "over 1 MB"
            } else if all + size > DOCS_BYTES {
                "over 5 MB in all"
            } else {
                all += size;
                if path == "api.md" {
                    start = ": start with api.md";
                }
                entries.push(format!("{mode},{object},{path}"));
                continue;
            };
            left.push(format!("{} ({why})", path.replace(char::is_control, "?")));
        }
        let mut said = "Its docs folder at the released version has no file to hand over.".to_owned();
        if !entries.is_empty() {
            let tree = git::tree_with(&repo, "--empty", &entries).await?;
            git::export(&repo, &tree, &self.run_dir(a.id).join("in/uses").join(&p.slug)).await?;
            said = format!("Its docs folder at the released version is in /in/uses/{}/{start}. A note, not an order.", p.slug);
        }
        if !left.is_empty() {
            let more = left.len().saturating_sub(20);
            left.truncate(20);
            let more = if more > 0 { format!(" and {more} more") } else { String::new() };
            said.push_str(&format!(" Left out: {}{more}.", left.join(", ")));
        }
        Ok(said)
    }
}

/// Keeps the list of containers, for `Engine::containers`.
pub(crate) type Known = Mutex<Containers>;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hunt::tests::{engine, ticket};
    use store::work::Start;

    #[test]
    fn requests_go_only_to_products_that_are_used() {
        let all = containers(
            "/m-app-rift\tapp\t3,4\t\t172.18.0.2 \n/m-app-nashor\tapp\t\t\t172.19.0.2 \n/m-job-1\tjob\t3\t\t172.20.0.2 \n\
             /m-step-7\tstep\t3\t7\t172.21.0.2 \n/m-beside-7-3\tbeside\t3\t7\t172.22.0.2 \n/m-engine\t\t\t\t172.18.0.9 \n",
        );
        let from = |at: &str| all.get(&at.parse().unwrap());
        for app in ["172.18.0.2", "172.20.0.2"] {
            assert_eq!(reach(from(app), 3), Reach::App);
        }
        assert_eq!(reach(from("172.18.0.2"), 4), Reach::App);
        // A step reaches the one beside it, never the product the person uses.
        assert_eq!(reach(from("172.21.0.2"), 3), Reach::Beside(7));
        // Not one it does not use; not from the used product, from one beside a step, from mandalia
        // itself or from anywhere else.
        assert_eq!(reach(from("172.18.0.2"), 5), Reach::Not);
        for other in ["172.19.0.2", "172.22.0.2", "172.18.0.9", "172.18.0.1"] {
            assert_eq!(reach(from(other), 3), Reach::Not, "{other}");
        }
        assert_eq!((port(3), Engine::way_of(port(3)), Engine::way_of(port(0))), (20_003, 3, 0));
    }

    /// A product with these files, adopted and released, its repository bare as mandalia's are.
    async fn released(e: &Engine, key: &str, slug: &str, name: &str, files: &[(&str, &[u8])], link: Option<(&str, &str)>) -> Product {
        let from = e.config.data.join("from").join(slug);
        let manifest: &[u8] = br#"{"schema":1,"checks":[{"name":"a","run":"true"}],"run":{"command":"x","health":"/","pages":"dist"}}"#;
        for (file, content) in [("mandalia.json", manifest)].iter().chain(files) {
            let to = from.join(file);
            fs::create_dir_all(to.parent().unwrap()).await.unwrap();
            fs::write(to, content).await.unwrap();
        }
        if let Some((at, to)) = link {
            std::os::unix::fs::symlink(to, from.join(at)).unwrap();
        }
        for args in [&["init", "-q", "-b", "main"][..], &["add", "-A"], &["commit", "-q", "-m", "Start"]] {
            must(&from, args).await.unwrap();
        }
        let head = must(&from, &["rev-parse", "HEAD"]).await.unwrap();
        fs::create_dir_all(e.repo(slug).parent().unwrap()).await.unwrap();
        must(&from, &["clone", "-q", "--bare", ".", e.repo(slug).to_str().unwrap()]).await.unwrap();
        let p = e.store.adopt_product(key, slug, name, &head, false).await.unwrap();
        e.store.released(p.id, &head, false).await.unwrap();
        e.store.product_by_id(p.id).await.unwrap()
    }

    async fn building(e: &Engine, p: &Product) -> Attempt {
        let t = ticket(e, p, "Connect").await;
        let start = Start { product: p.id, plan: None, ticket: Some(t), kind: StepKind::Build, model: Some(Model::Sonnet), fresh: false };
        e.store.start(&start).await.unwrap().unwrap()
    }

    #[tokio::test]
    #[ignore = "needs a database"]
    async fn the_docs_of_a_used_product_are_handed_over() {
        git::prepare().await.unwrap();
        let e = engine("used_docs").await;
        let big = vec![b'x'; 999_000];
        let too_big = vec![b'x'; 1_000_001];
        let picture: &[u8] = &[0x89, b'P', 0, 0xff];
        let mut files: Vec<(String, &[u8])> = (0..6).map(|n| (format!("docs/big{n}"), &big[..])).collect();
        files.extend([("docs/api.md", &b"See examples/."[..]), ("docs/examples/a b.png", picture), ("docs/huge", &too_big), ("server.js", b"secret")].map(|(f, c)| (f.to_owned(), c)));
        let files: Vec<(&str, &[u8])> = files.iter().map(|(f, c)| (f.as_str(), *c)).collect();
        released(&e, "NSH", "nashor", "Nashor", &files, Some(("docs/latest", "../server.js"))).await;
        let rift = released(&e, "RFT", "rift", "Rift", &[], None).await;
        let a = building(&e, &rift).await;
        let said = e.used_notes(&a, &rift, &["nashor".into()], "", true).await.unwrap();

        let dir = e.run_dir(a.id).join("in/uses/nashor");
        assert_eq!(std::fs::read(dir.join("api.md")).unwrap(), b"See examples/.");
        assert_eq!(std::fs::read(dir.join("examples/a b.png")).unwrap(), picture);
        let mut there: Vec<String> = std::fs::read_dir(&dir).unwrap().map(|f| f.unwrap().file_name().into_string().unwrap()).collect();
        there.sort();
        // Five of the large ones fit in 5 MB. Nothing outside docs, no link, no file over 1 MB.
        assert_eq!(there, ["api.md", "big0", "big1", "big2", "big3", "big4", "examples"]);
        assert_eq!(std::fs::read_dir(e.run_dir(a.id).join("in/uses")).unwrap().count(), 1);
        assert!(said.contains("in /in/uses/nashor/: start with api.md"), "{said}");
        assert!(said.contains("Left out: big5 (over 5 MB in all), huge (over 1 MB), latest (a link)."), "{said}");
    }

    #[tokio::test]
    #[ignore = "needs a database"]
    async fn a_product_named_in_the_ticket_is_described() {
        git::prepare().await.unwrap();
        let e = engine("used_named").await;
        let docs: &[(&str, &[u8])] = &[("docs/api.md", b"# API")];
        for (key, slug, name) in [("NSH", "nashor", "Nashor"), ("PRD", "porodigy", "Porodigy"), ("HRD", "herald", "Rift Herald"), ("BRN", "baron", "Baron"), ("GRM", "gromp", "Gromp")] {
            released(&e, key, slug, name, docs, None).await;
        }
        let rift = released(&e, "RFT", "rift", "Rift", &[], None).await;
        let a = building(&e, &rift).await;
        // The ticket's branch names one of them; main names none.
        let work = e.config.data.join("work");
        fs::create_dir_all(&work).await.unwrap();
        fs::write(work.join("mandalia.json"), r#"{"schema":1,"uses":["baron"],"checks":[{"name":"a","run":"true"}],"run":{"command":"x","health":"/","pages":"dist"}}"#).await.unwrap();
        let uses = e.uses_for_build(&rift, &work).await.unwrap();
        let text = "Rift asks nashor, reads `PORODIGY_URL` and the Rift Herald, not Grompy or nobody.";
        let said = e.used_notes(&a, &rift, &uses, text, true).await.unwrap();

        let line = |slug: &str| said.lines().find(|l| l.contains(&format!("(`{slug}`)"))).unwrap_or_else(|| panic!("{slug} in {said}"));
        for slug in ["nashor", "porodigy", "herald", "baron"] {
            assert!(line(slug).contains(&format!("may add `{slug}`")), "{said}");
            assert!(e.run_dir(a.id).join(format!("in/uses/{slug}/api.md")).exists(), "{slug}");
        }
        assert!(line("baron").contains("runs beside this step"), "{said}");
        assert!(line("nashor").contains("only once main or the branch names it") && !line("nashor").contains("runs beside this step"), "{said}");
        assert!(!said.contains("`gromp`") && !said.contains("(`rift`)"), "{said}");
        assert!(said.contains("not a question for the person"), "{said}");
        assert_eq!(e.used_notes(&a, &rift, &["nobody".into(), "rift".into()], "nobody, Rift", true).await.unwrap(), "");
    }
}
