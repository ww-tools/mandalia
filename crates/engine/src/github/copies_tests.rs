//! GitHub is bare repositories on disk and the stand-in for gh; the look for keys is the real one.
// The whole file is tests, which this tells the check of the size.
#[cfg(test)]
use super::*;
use crate::git::must;
use crate::run::run_with;
use std::path::PathBuf;
use std::sync::Mutex;

const STEP: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../images/step");

pub(in crate::github) struct World {
    pub(in crate::github) t: PathBuf,
    pub(in crate::github) repo: PathBuf,
    work: PathBuf,
    /// The row as it was each time it was written.
    kept: Mutex<Vec<Mirror>>,
    calls: Mutex<u32>,
    /// The product's present name.
    name: Mutex<String>,
}

impl World {
    pub(in crate::github) async fn new(test: &str) -> World {
        git::prepare().await.unwrap();
        let t = std::env::temp_dir().join(format!("mandalia-copies-{test}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&t);
        std::fs::create_dir_all(t.join("config")).unwrap();
        std::fs::write(t.join("config/signed-in"), "").unwrap();
        let (repo, work) = (t.join("product.git"), t.join("work"));
        must(&t, &["init", "-q", "--bare", "-b", "main", repo.to_str().unwrap()]).await.unwrap();
        must(&t, &["clone", "-q", repo.to_str().unwrap(), work.to_str().unwrap()]).await.unwrap();
        let w = World { t, repo, work, kept: Mutex::default(), calls: Mutex::default(), name: Mutex::new("Tips".into()) };
        w.commit("page.txt", "start\n").await;
        w
    }

    /// A change lands on the product's main.
    pub(in crate::github) async fn commit(&self, file: &str, text: &str) -> String {
        if let Some(folder) = self.work.join(file).parent() {
            std::fs::create_dir_all(folder).unwrap();
        }
        std::fs::write(self.work.join(file), text).unwrap();
        must(&self.work, &["add", "-A"]).await.unwrap();
        must(&self.work, &["commit", "-q", "-m", "A change"]).await.unwrap();
        must(&self.work, &["push", "-q", "origin", "HEAD:refs/heads/main"]).await.unwrap();
        self.main().await
    }

    /// As `commit`, on top of what main became without the working copy.
    async fn commit_after_pull(&self, file: &str, text: &str) -> String {
        must(&self.work, &["pull", "-q", "--ff-only", "origin", "main"]).await.unwrap();
        self.commit(file, text).await
    }

    fn tags(&self) -> Vec<String> {
        let o = std::process::Command::new("git").arg("-C").arg(&self.repo).args(["for-each-ref", "--format=%(refname)", "refs/tags"]).output().unwrap();
        String::from_utf8_lossy(&o.stdout).lines().map(str::to_owned).collect()
    }

    async fn main(&self) -> String {
        must(&self.repo, &["rev-parse", "main"]).await.unwrap()
    }

    /// One round, `later` after now.
    async fn round_in(&self, m: &mut Mirror, later: TimeDelta) -> Option<Ask> {
        self.tried(m, false, later).await.map(|(ask, _)| ask)
    }

    async fn tried(&self, m: &mut Mirror, look: bool, later: TimeDelta) -> Option<(Ask, String)> {
        let name = self.name.lock().unwrap().clone();
        let about = About { name: &name, folder: "tips-folder", account: "test-person", place: "test-person", purpose: "Splits a tip", tags: &self.tags() };
        tried(self, &self.repo, &about, m, &self.main().await, look, Utc::now() + later).await.unwrap()
    }

    /// Someone with access changes a file in the repository on GitHub.
    async fn there_commit(&self, author: &str, file: &str, text: &str) -> String {
        let at = self.at("test-person/tips");
        let elsewhere = self.t.join("elsewhere");
        let _ = std::fs::remove_dir_all(&elsewhere);
        must(&self.t, &["clone", "-q", at.to_str().unwrap(), elsewhere.to_str().unwrap()]).await.unwrap();
        std::fs::write(elsewhere.join(file), text).unwrap();
        must(&elsewhere, &["add", "-A"]).await.unwrap();
        must(&elsewhere, &["commit", "-q", "-m", "Theirs", &format!("--author={author} <a@b.c>")]).await.unwrap();
        must(&elsewhere, &["push", "-q", "origin", "main"]).await.unwrap();
        self.their_main("tips").await.unwrap()
    }

    fn rename(&self, name: &str) {
        *self.name.lock().unwrap() = name.to_owned();
    }

    async fn round(&self, m: &mut Mirror) -> Option<Ask> {
        self.round_in(m, TimeDelta::zero()).await
    }

    pub(in crate::github) fn at(&self, name: &str) -> PathBuf {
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

    pub(in crate::github) fn about(&self, name: &str) -> serde_json::Value {
        serde_json::from_str(&std::fs::read_to_string(self.at(&format!("test-person/{name}")).join("stand-in.json")).unwrap()).unwrap()
    }

    pub(in crate::github) fn switch(&self, name: &str, on: bool) {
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

    async fn fetched(&self, url: &str) -> Result<PathBuf> {
        let dir = self.t.join("fetched");
        let _ = std::fs::remove_dir_all(&dir);
        must(&self.t, &["clone", "-q", "--bare", "--single-branch", "-b", "main", url, dir.to_str().unwrap()]).await?;
        Ok(dir)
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
async fn github_lets_a_lock_file_with_pgpass_through() {
    let w = World::new("pgpass").await;
    // Put together here, as this file is searched too.
    let (pg, word) = (["pg", "pass"].concat(), ["pass", "word"].concat());
    w.commit("package.json", &format!("{{\n  \"dependencies\": {{\n    \"{pg}\": \"^1.0.5\"\n  }}\n}}\n")).await;
    w.commit("package-lock.json", &format!("      \"dependencies\": {{\n        \"{pg}\": \"1.x\"\n      }}\n")).await;
    let main = w.commit("web/pnpm-lock.yaml", &format!("      {pg}: 1.0.5\n")).await;
    // "all" is what is asked for a public product.
    let found = w.scan(&main, None, true).await.unwrap();
    assert!(found.is_empty(), "{:?}", found.iter().map(|f| (&f.kind, &f.file)).collect::<Vec<_>>());

    // A version elsewhere counts as before, and so does what is no version in a list of packages.
    w.commit("settings.yaml", &format!("{word}: 1.0.5\n")).await;
    w.commit("web/package.json", &format!("\"{word}\": \"12345678\"\n")).await;
    w.commit("npm-shrinkwrap.json", &format!("\"url\": \"postgres://app:{}@db/app\"\n", ["hunter2", "x"].concat())).await;
    w.commit("web/package-lock.json", &format!("\"author\": \"someone@{}\"\n", ["somewhere", ".org"].concat())).await;
    let main = w.commit("Cargo.toml", &format!("token = \"{}{}\"\n", "ghp_", "a".repeat(36))).await;
    let mut found: Vec<_> = w.scan(&main, None, true).await.unwrap().into_iter().map(|f| (f.file.unwrap_or_default(), f.kind)).collect();
    found.sort();
    let expected =
        [("Cargo.toml", "a GitHub token"), ("npm-shrinkwrap.json", "a password"), ("settings.yaml", "a password"), ("web/package-lock.json", "an email address"), ("web/package.json", "a password")];
    assert_eq!(found, expected.map(|(file, kind)| (file.to_owned(), kind.to_owned())));
}

#[tokio::test]
async fn github_gets_the_version_tags() {
    let w = World::new("tags").await;
    let mut m = on();
    w.round(&mut m).await;
    let first = w.main().await;
    let next = w.commit("page.txt", "more\n").await;
    must(&w.repo, &["update-ref", "refs/tags/v0.2.0", &next]).await.unwrap();
    w.round(&mut m).await;
    let there = w.at("test-person/tips");
    assert_eq!(git::rev(&there, "refs/tags/v0.2.0").await.unwrap(), Some(next.clone()));
    // A tag on a version that was sent long ago, with nothing new on main.
    must(&w.repo, &["update-ref", "refs/tags/v0.1.0", &first]).await.unwrap();
    assert!(w.tried(&mut m, true, TimeDelta::zero()).await.is_none());
    assert_eq!(git::rev(&there, "refs/tags/v0.1.0").await.unwrap(), Some(first.clone()));
    // One that is there is never moved.
    must(&w.repo, &["update-ref", "refs/tags/v0.1.0", &next]).await.unwrap();
    w.tried(&mut m, true, TimeDelta::zero()).await;
    assert_eq!((git::rev(&there, "refs/tags/v0.1.0").await.unwrap(), m.note), (Some(first), None));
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
async fn github_repository_follows_the_name() {
    let w = World::new("named").await;
    w.rename("Tip Splitter!");
    let mut m = on();
    w.round(&mut m).await;
    assert_eq!((w.there(), m.name.as_deref()), (vec!["tip-splitter".to_owned()], Some("test-person/tip-splitter")));

    // What the person reads before the yes is what happens then.
    let told = |m: &Mirror, name: &str| new_name(m, name, "tips-folder");
    assert_eq!((told(&m, "Bill Share").as_deref(), told(&m, "Ω!").as_deref()), (Some("bill-share"), Some("tips-folder")));
    assert_eq!((told(&m, "Tip splitter"), told(&Mirror { on: false, ..m.clone() }, "Bill Share")), (None, None));

    // Renamed with nothing to send, and found by its number afterwards.
    w.rename("Bill Share");
    w.round(&mut m).await;
    assert_eq!((w.there(), m.name.as_deref()), (vec!["bill-share".to_owned()], Some("test-person/bill-share")));
    let next = w.commit("page.txt", "more\n").await;
    w.round(&mut m).await;
    assert_eq!(w.their_main("bill-share").await, Some(next));
    let calls = *w.calls.lock().unwrap();
    w.round(&mut m).await;
    assert_eq!(*w.calls.lock().unwrap(), calls);

    // A failed rename holds nothing up, and is tried again later.
    w.switch("no-rename", true);
    w.rename("Fair Share");
    let next = w.commit("page.txt", "still sent\n").await;
    w.round(&mut m).await;
    assert_eq!((w.their_main("bill-share").await, m.sent.as_deref(), m.note.as_deref(), m.state.fails), (Some(next.clone()), Some(next.as_str()), None, 0));
    let calls = *w.calls.lock().unwrap();
    w.round(&mut m).await;
    assert_eq!(*w.calls.lock().unwrap(), calls, "tried again at once");
    w.switch("no-rename", false);
    w.round_in(&mut m, TimeDelta::hours(2)).await;
    assert_eq!(w.there(), ["fair-share"]);

    // A name that is taken: the old one stays, and it is not asked for again and again.
    std::fs::create_dir_all(w.at("test-person/taken")).unwrap();
    w.rename("Taken");
    w.round(&mut m).await;
    assert_eq!((w.there(), m.name.as_deref()), (vec!["fair-share".to_owned(), "taken".to_owned()], Some("test-person/fair-share")));
    let calls = *w.calls.lock().unwrap();
    w.round_in(&mut m, TimeDelta::days(2)).await;
    assert_eq!(*w.calls.lock().unwrap(), calls);
    assert_eq!((told(&m, "Taken"), told(&m, "Bill Share").as_deref()), (None, Some("bill-share")));

    // Nothing is left of the name: the folder's is used.
    w.rename("Ω!");
    w.round(&mut m).await;
    assert_eq!(m.name.as_deref(), Some("test-person/tips-folder"));
}

#[tokio::test]
async fn github_keeps_a_name_the_person_gave() {
    let w = World::new("theirs").await;
    let mut m = on();
    w.round(&mut m).await;
    std::fs::rename(w.at("test-person/tips"), w.at("test-person/mine")).unwrap();
    // Noticed only now, together with the product's new name, and later too.
    for (name, page) in [("Bill Share", "more\n"), ("Fair Share", "last\n")] {
        w.rename(name);
        let next = w.commit("page.txt", page).await;
        w.round(&mut m).await;
        assert_eq!((w.there(), m.name.as_deref(), w.their_main("mine").await), (vec!["mine".to_owned()], Some("test-person/mine"), Some(next)));
        assert_eq!(new_name(&m, "Another Name", "tips"), None);
    }

    // Only its capitals changed. Neither a new name of the product nor going back to the old one,
    // which differs from theirs in capitals alone, makes it mandalia's again.
    let w = World::new("capitals").await;
    let mut m = on();
    w.round(&mut m).await;
    std::fs::rename(w.at("test-person/tips"), w.at("test-person/Tips")).unwrap();
    for (name, page) in [("Bill Share", "more\n"), ("Tips", "again\n"), ("Fair Share", "last\n")] {
        w.rename(name);
        let next = w.commit("page.txt", page).await;
        w.round(&mut m).await;
        assert_eq!((w.there(), m.name.as_deref(), w.their_main("Tips").await), (vec!["Tips".to_owned()], Some("test-person/Tips"), Some(next)));
    }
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

/// A product whose copy was sent, then changed on GitHub.
async fn changed_there(test: &str, file: &str, text: &str) -> (World, Mirror, String) {
    let w = World::new(test).await;
    let mut m = on();
    w.round(&mut m).await;
    let theirs = w.there_commit("Ann", file, text).await;
    (w, m, theirs)
}

#[tokio::test]
async fn github_changes_come_in_after_a_yes() {
    let (w, mut m, _) = changed_there("yes", "page.txt", "theirs\n").await;
    for i in 0..3 {
        w.there_commit("Ann", &format!("file{i}.txt"), "x").await;
    }
    // Names are whatever someone there chose.
    let theirs = w.there_commit(&format!("Bo\u{202e}{}", "b".repeat(60)), "file3.txt", "x").await;
    // As after a restored backup: everything was sent, so only a look notices.
    let (start, sent) = (w.main().await, m.sent_at);
    assert!(w.tried(&mut m, false, TimeDelta::zero()).await.is_none());
    let (ask, why) = w.tried(&mut m, true, TimeDelta::zero()).await.expect("a question");
    assert_eq!((ask.text.as_str(), ask.recommended), (BRING, 1));
    assert_eq!((ask.options[0].label.as_str(), ask.options[1].label.as_str()), ("Bring them in", "Not now"));
    let bo = format!("Bo{}…", "b".repeat(38));
    assert_eq!(why, format!("5 changes were made there, by {bo} and Ann, in file0.txt, file1.txt, file2.txt and 2 more files."));
    assert_eq!((m.state.theirs.as_ref(), m.note.as_deref(), m.sent_at), (Some(&theirs), Some(DIVERGED), sent));
    // Nothing moves without a yes, and "Not now" is not asked again until there is more there.
    assert_eq!(w.main().await, start);
    m.state.0.declined = m.state.0.theirs.take();
    assert!(w.tried(&mut m, true, TimeDelta::hours(2)).await.is_none());
    let asked = w.there_commit("Ann", "more.txt", "x").await;
    let (_, why) = w.tried(&mut m, true, TimeDelta::hours(4)).await.expect("asked again");
    assert!(why.starts_with("6 changes"), "{why}");

    // A yes is for what was shown: what came later waits for its own.
    let later = w.there_commit("Eve", "later.txt", "x").await;
    assert_eq!(agreed(&w, &w.repo, &mut m, &asked, Utc::now()).await.unwrap(), TakenIn::Took(asked.clone()));
    assert_eq!(w.main().await, asked);
    let (_, why) = w.tried(&mut m, false, TimeDelta::hours(4)).await.map_or_else(|| (None, String::new()), |(a, why)| (Some(a), why));
    assert_eq!(why, "1 change was made there, by Eve, in later.txt.");
    agreed(&w, &w.repo, &mut m, &later, Utc::now()).await.unwrap();

    // Sending goes on by itself.
    let next = w.commit_after_pull("page.txt", "after\n").await;
    assert!(w.round(&mut m).await.is_none());
    assert_eq!((w.their_main("tips").await, m.note.as_deref()), (Some(next), None));
}

#[tokio::test]
async fn github_changes_that_do_not_fit_are_kept() {
    let (w, mut m, theirs) = changed_there("clash", "page.txt", "theirs\n").await;
    let ours = w.commit("page.txt", "ours\n").await;
    w.round(&mut m).await.expect("a question");
    assert_eq!(agreed(&w, &w.repo, &mut m, &theirs, Utc::now()).await.unwrap(), TakenIn::DoesNotFit("page.txt".into()));
    assert_eq!((w.main().await, w.their_main("tips").await), (ours.clone(), Some(theirs)));
    let note = m.note.clone().unwrap();
    assert!(note.starts_with(NO_FIT) && note.contains("in page.txt."), "{note}");
    // Neither asked again nor forgotten while both stay as they are.
    for hours in [2, 4] {
        assert!(w.tried(&mut m, true, TimeDelta::hours(hours)).await.is_none());
        assert_eq!(m.note.as_deref(), Some(note.as_str()));
    }
    // The change is undone on GitHub: asked again, and now it fits.
    let undone = w.there_commit("Ann", "page.txt", "start\n").await;
    w.tried(&mut m, false, TimeDelta::hours(6)).await.expect("asked again");
    assert!(matches!(agreed(&w, &w.repo, &mut m, &undone, Utc::now()).await.unwrap(), TakenIn::Joined(_)));
    w.round(&mut m).await;
    assert_eq!((w.their_main("tips").await, m.note.as_deref()), (Some(w.main().await), None));
}

#[tokio::test]
async fn a_copied_tag_is_not_sent_as_a_version() {
    let w = World::new("copied-tags").await;
    let old = w.main().await;
    let new = w.commit("page.txt", "more\n").await;
    must(&w.repo, &["update-ref", "refs/tags/v0.1.0", &old]).await.unwrap();
    must(&w.repo, &["update-ref", "refs/tags/v0.2.0", &new]).await.unwrap();
    let finished = |name: &str| Release {
        id: 1,
        product_id: 1,
        name: name.into(),
        description: String::new(),
        notes: String::new(),
        package_only: false,
        package_tree: None,
        package_sha256: None,
        package_sent_at: None,
        package_repo: None,
        package_also: false,
        released_at: None,
        due_on: None,
        commit_hash: Some(new.clone()),
        tickets: 0,
    };
    assert_eq!(version_tags(&w.repo, &[finished("0.1.0"), finished("0.2.0")]).await.unwrap(), ["refs/tags/v0.2.0"]);
}
