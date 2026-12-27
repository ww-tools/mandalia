//! GitHub is bare repositories on disk and the stand-in for gh; the look for keys is the real one.
use super::*;
use crate::git::must;
use crate::run::run_with;
use std::path::PathBuf;
use std::sync::Mutex;
use store::github::ADOPTED_ON_GITHUB;

const STEP: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../images/step");

struct World {
    t: PathBuf,
    repo: PathBuf,
    work: PathBuf,
    /// The row as it was each time it was written.
    kept: Mutex<Vec<Mirror>>,
    calls: Mutex<u32>,
}

impl World {
    async fn new(test: &str) -> World {
        git::prepare().await.unwrap();
        let t = std::env::temp_dir().join(format!("mandalia-copies-{test}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&t);
        std::fs::create_dir_all(t.join("config")).unwrap();
        std::fs::write(t.join("config/signed-in"), "").unwrap();
        let (repo, work) = (t.join("product.git"), t.join("work"));
        must(&t, &["init", "-q", "--bare", "-b", "main", repo.to_str().unwrap()]).await.unwrap();
        must(&t, &["clone", "-q", repo.to_str().unwrap(), work.to_str().unwrap()]).await.unwrap();
        let w = World { t, repo, work, kept: Mutex::default(), calls: Mutex::default() };
        w.commit("page.txt", "start\n").await;
        w
    }

    /// A change lands on the product's main.
    async fn commit(&self, file: &str, text: &str) -> String {
        if let Some(folder) = self.work.join(file).parent() {
            std::fs::create_dir_all(folder).unwrap();
        }
        std::fs::write(self.work.join(file), text).unwrap();
        must(&self.work, &["add", "-A"]).await.unwrap();
        must(&self.work, &["commit", "-q", "-m", "A change"]).await.unwrap();
        must(&self.work, &["push", "-q", "origin", "HEAD:refs/heads/main"]).await.unwrap();
        self.main().await
    }

    async fn main(&self) -> String {
        must(&self.repo, &["rev-parse", "main"]).await.unwrap()
    }

    /// One round, `later` after now.
    async fn round_in(&self, m: &mut Mirror, later: TimeDelta) -> Option<Ask> {
        let about = About { slug: "tips", account: "test-person", place: "test-person", purpose: "Splits a tip" };
        tried(self, &self.repo, &about, m, &self.main().await, Utc::now() + later).await.unwrap()
    }

    async fn round(&self, m: &mut Mirror) -> Option<Ask> {
        self.round_in(m, TimeDelta::zero()).await
    }

    fn at(&self, name: &str) -> PathBuf {
        self.t.join(format!("github/{name}.git"))
    }

    fn there(&self) -> Vec<String> {
        let Ok(all) = std::fs::read_dir(self.t.join("github/test-person")) else { return vec![] };
        let mut names: Vec<String> = all.map(|d| d.unwrap().file_name().to_string_lossy().trim_end_matches(".git").to_owned()).collect();
        names.sort();
        names
    }

    async fn their_main(&self, name: &str) -> Option<String> {
        git::rev(&self.at(&format!("test-person/{name}")), "main").await.unwrap()
    }

    fn about(&self, name: &str) -> serde_json::Value {
        serde_json::from_str(&std::fs::read_to_string(self.at(&format!("test-person/{name}")).join("stand-in.json")).unwrap()).unwrap()
    }

    fn switch(&self, name: &str, on: bool) {
        let at = self.t.join(name);
        if on { std::fs::write(at, "").unwrap() } else { std::fs::remove_file(at).unwrap() }
    }
}

impl Hub for World {
    async fn api(&self, args: &[&str]) -> Result<Out> {
        *self.calls.lock().unwrap() += 1;
        let script = format!("{STEP}/scripted-gh.mjs");
        let config = self.t.join("config");
        let all: Vec<&str> = [script.as_str(), "api"].into_iter().chain(args.iter().copied()).collect();
        run_with("node", &all, &[("GH_CONFIG_DIR", config.to_str().unwrap())], Duration::from_secs(60)).await
    }

    async fn git(&self, args: &[&str]) -> Result<Out> {
        *self.calls.lock().unwrap() += 1;
        assert!(!args.iter().any(|a| a.contains("force") || a.starts_with('+') || *a == "-f"), "{args:?}");
        git::git(&self.repo, args).await
    }

    async fn scan(&self, main: &str, since: Option<&str>, all: bool) -> Result<Vec<Found>> {
        let script = format!("{STEP}/scan.mjs");
        let args = [script.as_str(), self.repo.to_str().unwrap(), main, since.unwrap_or("-"), if all { "all" } else { "keys" }];
        let o = run_with("node", &args, &[("HOME", "/nonexistent")], Duration::from_secs(60)).await?;
        assert!(o.ok, "{}", o.stderr);
        Ok(serde_json::from_str(&o.stdout)?)
    }

    fn url(&self, full_name: &str) -> String {
        self.at(full_name).to_string_lossy().into_owned()
    }

    async fn keep(&self, m: &Mirror) -> Result<()> {
        self.kept.lock().unwrap().push(m.clone());
        Ok(())
    }
}

fn on() -> Mirror {
    Mirror { on: true, ..Mirror::default() }
}

#[tokio::test]
async fn github_makes_one_private_repository_per_product() {
    let w = World::new("one").await;
    let mut m = on();
    assert!(w.round(&mut m).await.is_none());
    assert_eq!((w.there(), m.name.as_deref()), (vec!["tips".to_owned()], Some("test-person/tips")));
    let about = w.about("tips");
    assert_eq!((about["private"].as_bool(), about["actions"].as_bool(), about["description"].as_str()), (Some(true), Some(false), Some("Splits a tip")));
    assert_eq!(w.their_main("tips").await, Some(w.main().await));
    // Its number is written directly after it is made, before anything is sent.
    assert!(w.kept.lock().unwrap().iter().any(|k| k.id.is_some() && k.sent.is_none()));
    // A second round asks GitHub nothing.
    let calls = *w.calls.lock().unwrap();
    w.round(&mut m).await;
    assert_eq!(*w.calls.lock().unwrap(), calls);
    // A crash between making it and writing that down: the empty repository is taken up again.
    let before_the_number = w.kept.lock().unwrap().iter().find(|k| k.state.making.is_some()).unwrap().clone();
    std::fs::remove_dir_all(w.at("test-person/tips")).unwrap();
    must(&w.t, &["init", "-q", "--bare", "-b", "main", w.at("test-person/tips").to_str().unwrap()]).await.unwrap();
    std::fs::write(w.at("test-person/tips").join("stand-in.json"), about.to_string()).unwrap();
    let mut again = before_the_number;
    w.round(&mut again).await;
    assert_eq!((w.there(), again.id), (vec!["tips".to_owned()], m.id));
    assert_eq!(w.their_main("tips").await, Some(w.main().await));
}

#[tokio::test]
async fn github_follows_main() {
    let w = World::new("follows").await;
    let mut m = on();
    w.round(&mut m).await;
    let next = w.commit("page.txt", "more\n").await;
    w.round(&mut m).await;
    assert_eq!((w.their_main("tips").await, m.sent.as_deref()), (Some(next.clone()), Some(next.as_str())));

    // Without a network nothing is said at first, and it waits longer each time.
    w.switch("offline", true);
    let last = w.commit("page.txt", "last\n").await;
    w.round(&mut m).await;
    assert_eq!((m.state.fails, m.note.as_deref()), (1, None));
    let calls = *w.calls.lock().unwrap();
    w.round(&mut m).await;
    assert_eq!(*w.calls.lock().unwrap(), calls, "tried again at once");
    for fails in 2..10 {
        w.round_in(&mut m, TimeDelta::hours(fails)).await;
    }
    assert!(m.state.next.unwrap() <= Utc::now() + TimeDelta::hours(10));
    assert_eq!(m.note, None);
    w.round_in(&mut m, TimeDelta::hours(25)).await;
    assert_eq!(m.note.as_deref(), Some(A_DAY));
    w.switch("offline", false);
    w.round_in(&mut m, TimeDelta::hours(27)).await;
    assert_eq!((w.their_main("tips").await, m.note.as_deref(), m.state.fails), (Some(last), None, 0));

    // A renamed repository is followed by its number.
    std::fs::rename(w.at("test-person/tips"), w.at("test-person/renamed")).unwrap();
    let after = w.commit("page.txt", "renamed\n").await;
    w.round(&mut m).await;
    assert_eq!((w.their_main("renamed").await, m.name.as_deref(), w.there()), (Some(after), Some("test-person/renamed"), vec!["renamed".to_owned()]));

    // A change made on GitHub stays, and nothing is sent over it.
    let elsewhere = w.t.join("elsewhere");
    must(&w.t, &["clone", "-q", w.at("test-person/renamed").to_str().unwrap(), elsewhere.to_str().unwrap()]).await.unwrap();
    std::fs::write(elsewhere.join("theirs.txt"), "theirs").unwrap();
    must(&elsewhere, &["add", "-A"]).await.unwrap();
    must(&elsewhere, &["commit", "-q", "-m", "Theirs"]).await.unwrap();
    must(&elsewhere, &["push", "-q", "origin", "main"]).await.unwrap();
    let theirs = w.their_main("renamed").await;
    w.commit("page.txt", "ours\n").await;
    w.round(&mut m).await;
    assert_eq!((w.their_main("renamed").await, m.note.as_deref()), (theirs, Some(DIVERGED)));
}

#[tokio::test]
async fn github_never_touches_a_foreign_repository() {
    let w = World::new("foreign").await;
    // One with someone's work in it, and one of theirs with nothing in it yet.
    for (name, private) in [("tips", true), ("tips-2", true)] {
        let at = w.at(&format!("test-person/{name}"));
        must(&w.t, &["init", "-q", "--bare", "-b", "main", at.to_str().unwrap()]).await.unwrap();
        std::fs::write(at.join("stand-in.json"), serde_json::json!({ "id": name.len(), "private": private }).to_string()).unwrap();
    }
    let other = w.t.join("other");
    must(&w.t, &["clone", "-q", w.at("test-person/tips").to_str().unwrap(), other.to_str().unwrap()]).await.unwrap();
    std::fs::write(other.join("theirs.txt"), "theirs").unwrap();
    must(&other, &["add", "-A"]).await.unwrap();
    must(&other, &["commit", "-q", "-m", "Theirs"]).await.unwrap();
    must(&other, &["push", "-q", "origin", "HEAD:refs/heads/main"]).await.unwrap();
    let theirs = w.their_main("tips").await;
    // Also when mandalia once meant to make it: something is in it, so it is not the one.
    for making in [None, Some("test-person/tips".to_owned())] {
        let mut m = on();
        m.state.0.making = making;
        w.round(&mut m).await;
        assert_ne!(m.name.as_deref(), Some("test-person/tips"));
        assert_ne!(m.name.as_deref(), Some("test-person/tips-2"));
    }
    assert_eq!((w.their_main("tips").await, w.their_main("tips-2").await), (theirs, None));
    assert_eq!(w.there(), ["tips", "tips-2", "tips-3", "tips-4"]);
}

#[tokio::test]
async fn github_leaves_adopted_products_alone() {
    // mandalia itself is a product that was taken in: its code goes to GitHub another way, and it
    // must never get a second repository.
    let w = World::new("adopted").await;
    let mut mandalia = Mirror { on: ADOPTED_ON_GITHUB, ..Mirror::default() };
    assert!(w.round(&mut mandalia).await.is_none());
    w.commit("page.txt", "more\n").await;
    w.round_in(&mut mandalia, TimeDelta::days(2)).await;
    assert_eq!((w.there(), *w.calls.lock().unwrap()), (vec![], 0));
    // Those taken in before this are switched off as well.
    let migration = include_str!("../../../store/migrations/0008_github.sql");
    assert!(migration.contains("set github = false where id in (select product_id from events where kind = 'product.adopted')"));
    mandalia.on = true;
    w.round(&mut mandalia).await;
    assert_eq!(w.there(), ["tips"]);
}

#[tokio::test]
async fn github_holds_back_a_key() {
    let w = World::new("key").await;
    // Put together here, so that the search before mandalia's code is published finds no key in this file.
    let key = format!("ghp_{}", "Ab1".repeat(12));
    let password = format!("pass{}=\"hunter{}\"\n", "word", 2);
    // Taken out again later, but still in the history.
    w.commit("src/config.js", &format!("const t = \"{key}\";\n")).await;
    w.commit("src/config.js", "const t = \"\";\n").await;
    let mut m = on();
    let ask = w.round(&mut m).await.expect("a question");
    assert_eq!((w.there(), m.id, m.note.as_deref()), (vec![], None, Some(HELD)));
    assert!(ask.text.contains("a GitHub key in src/config.js"), "{}", ask.text);
    let row = format!("{m:?} {ask:?}");
    assert!(!row.contains(&key) && !row.contains(&key[4..]), "{row}");
    assert_eq!((ask.recommended, ask.options[0].label.as_str(), ask.options[1].label.as_str()), (0, "Keep it on this computer", "It is not a real key, send it"));

    // "Not a real key" lets these findings through, and only these.
    m.allowed.0 = std::mem::take(&mut m.state.0.found);
    assert!(w.round(&mut m).await.is_none());
    assert_eq!(w.their_main("tips").await, Some(w.main().await));
    let sent = w.their_main("tips").await;
    w.commit("notes.txt", &format!("{key}x\n")).await;
    assert!(w.round(&mut m).await.expect("asked again").text.contains("notes.txt"));
    assert_eq!(w.their_main("tips").await, sent);

    // A guess at a password does not hold back a private repository, but does a public one, also
    // when it was sent while the repository was private.
    let w = World::new("public").await;
    let mut m = on();
    w.commit("tests.txt", &password).await;
    assert!(w.round(&mut m).await.is_none());
    let mut about = w.about("tips");
    about["private"] = false.into();
    std::fs::write(w.at("test-person/tips").join("stand-in.json"), about.to_string()).unwrap();
    let sent = w.their_main("tips").await;
    w.commit("page.txt", "more\n").await;
    let ask = w.round(&mut m).await.expect("a question");
    assert!(ask.text.contains("a password in tests.txt") && ask.text.contains("public") && !ask.text.contains("hunter"), "{}", ask.text);
    assert_eq!(w.their_main("tips").await, sent);
}
