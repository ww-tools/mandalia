// The whole file is tests, which this tells the check of the size.
#[cfg(test)]
use super::super::copies::{About, Hub, tests::World, tried};
use super::*;
use crate::run::run_with;
use chrono::Utc;
use serde_json::{Value, json};
use std::process::Command;
use store::tickets::NewTicket;

const STEP: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../images/step");
const RUN: &str = r#""checks":[{"name":"t","run":"true"}],"run":{"command":"c","health":"/h","pages":"dist"}}"#;

/// GitHub as the copies' tests have it, with the real script that packs.
struct Stand<'a>(&'a World);

async fn node(args: &[&str], env: &[(&str, &str)]) -> Out {
    run_with("node", args, env, Duration::from_secs(120)).await.unwrap()
}

impl Shop for Stand<'_> {
    async fn pack(&self, commit: &str, library: &Shared, version: &str) -> Result<(PathBuf, Vec<Found>)> {
        let (script, name) = (format!("{STEP}/pack.mjs"), file_of(&library.name, version));
        let file = self.0.t.join("packed").join(version).join(&name);
        if !file.exists() {
            let (work, out) = (self.0.t.join(format!("work-{version}")), file.parent().unwrap().to_owned());
            std::fs::create_dir_all(&out)?;
            must(&self.0.t, &["clone", "-q", path(&self.0.repo)?, path(&work)?]).await?;
            must(&work, &["checkout", "-q", commit]).await?;
            let o = node(&[&script, "pack", path(&work)?, path(&out)?, &library.folder, version, &name], &[("npm_config_cache", path(&self.0.t.join("cache"))?)]).await;
            ensure!(o.ok, "{}", o.stderr);
        }
        let o = node(&[&script, "look", path(&file)?, &library.folder, &library.name, version], &[]).await;
        ensure!(o.ok, "{}", o.stderr);
        Ok((file, serde_json::from_str(&o.stdout)?))
    }

    async fn send(&self, mut job: Value, _: &Path) -> Result<Out> {
        let t = &self.0.t;
        job["repo"] = json!(self.0.repo);
        job["gh"] = json!(["node", format!("{STEP}/scripted-gh.mjs")]);
        job["github"] = json!(format!("{}/github/", t.display()));
        Ok(node(&[&format!("{STEP}/publish.mjs"), &job.to_string()], &[("GH_CONFIG_DIR", path(&t.join("config"))?)]).await)
    }
}

async fn engine(name: &str, base: &Path) -> Arc<Engine> {
    let server = std::env::var("TEST_DATABASE_URL").expect("run these with sh tools/database-tests.sh");
    let mut c = <sqlx::PgConnection as sqlx::Connection>::connect(&server).await.unwrap();
    sqlx::query(sqlx::AssertSqlSafe(format!("create database {name}"))).execute(&mut c).await.unwrap();
    let (address, options) = server.split_once('?').unwrap_or((&server, ""));
    let store = store::Store::open(&format!("{}/{name}?{options}", address.rsplit_once('/').unwrap().0)).await.unwrap();
    std::fs::create_dir_all(base.join("data/repos")).unwrap();
    std::fs::create_dir_all(base.join("template")).unwrap();
    let config = crate::Config {
        name: "t".into(),
        data: base.join("data"),
        products: base.into(),
        step_image: "step:1".into(),
        template: base.join("template"),
        scripted: true,
        port: 7700,
        claude_of: "t".into(),
    };
    Engine::new(store, config)
}

/// A release on GitHub: its tag, whether it is a draft, and its files with their state.
type There = (String, bool, Vec<(String, String)>);

/// A released library, with its copy kept on GitHub.
struct Library {
    w: World,
    e: Arc<Engine>,
    id: i64,
}

impl Library {
    async fn new(name: &str, note: &str) -> Library {
        Library::with(name, note, None).await
    }

    /// With what `from` holds in its folder too.
    async fn with(name: &str, note: &str, from: Option<&Path>) -> Library {
        let w = World::new(name).await;
        if let Some(from) = from {
            let o = Command::new("cp").arg("-r").arg(from).arg(w.t.join("work/lib")).status().unwrap();
            assert!(o.success());
        }
        let e = engine(name, &w.t).await;
        std::os::unix::fs::symlink(&w.repo, e.repo("tips")).unwrap();
        w.commit("lib/package.json", r#"{"name":"tips","files":["a.js","notes.md","fonts","ui"]}"#).await;
        w.commit("lib/notes.md", note).await;
        w.commit("lib/a.js", "export default 1;\n").await;
        let main = w.commit("mandalia.json", &format!(r#"{{"schema":1,"shares":"lib",{RUN}"#)).await;
        let id = e.store.adopt_product("TIP", "tips", "Tips", &main, true).await.unwrap().id;
        e.store.switch_github(id, true, crate::github::GONE).await.unwrap();
        let library = Library { w, e, id };
        library.released().await;
        library
    }

    async fn product(&self) -> Product {
        self.e.store.product_by_id(self.id).await.unwrap()
    }

    /// Main runs, gets its number, and its files are sent to GitHub.
    async fn released(&self) {
        let main = must(&self.w.repo, &["rev-parse", "main"]).await.unwrap();
        self.e.store.main_commit(self.id, &main).await.unwrap();
        self.e.store.released(self.id, &main, false).await.unwrap();
        crate::libraries::keep_released(&self.w.repo, &main).await.unwrap();
        self.e.number_package(&self.product().await).await.unwrap();
        self.copy().await;
    }

    async fn copy(&self) {
        let main = must(&self.w.repo, &["rev-parse", "main"]).await.unwrap();
        let mut m = self.e.store.mirror(self.id).await.unwrap();
        let about = About { name: "tips", folder: "tips", account: "test-person", place: "test-person", purpose: "Tips", tags: &[] };
        assert!(tried(&self.w, &self.w.repo, &about, &mut m, &main, true, Utc::now()).await.unwrap().is_none());
        self.e.store.save_mirror(self.id, &m).await.unwrap();
    }

    async fn change(&self, text: &str) {
        // The number's tag went into the bare repository, not main: the clone is still ahead.
        self.w.commit("lib/a.js", text).await;
        self.released().await;
    }

    async fn publish(&self) -> Option<String> {
        self.e.publish_library(&Stand(&self.w), &self.product().await).await.unwrap();
        self.e.store.publishing(self.id).await.unwrap().1
    }

    async fn numbers(&self) -> Vec<String> {
        self.e.store.numbered(self.id).await.unwrap().into_iter().rev().map(|r| r.name).collect()
    }

    fn there(&self) -> Vec<There> {
        self.releases_of("tips")
    }

    fn releases_of(&self, repo: &str) -> Vec<There> {
        let Ok(text) = std::fs::read_to_string(self.w.at(&format!("test-person/{repo}")).join("releases.json")) else { return vec![] };
        let all: Vec<Value> = serde_json::from_str(&text).unwrap();
        let word = |v: &Value| v.as_str().unwrap().to_owned();
        all.iter().map(|r| (word(&r["tag_name"]), r["draft"].as_bool().unwrap(), r["assets"].as_array().unwrap().iter().map(|a| (word(&a["name"]), word(&a["state"]))).collect())).collect()
    }

    fn private(&self) -> bool {
        self.w.about("tips")["private"].as_bool().unwrap()
    }

    /// A library whose package is not named like its repository, with GitHub connected.
    async fn with_cards(name: &str) -> Library {
        let l = Library::new(name, "Splits a tip.\n").await;
        l.e.store.keep("github", Some(&json!({ "account": "test-person", "place": "test-person" }))).await.unwrap();
        l.w.commit("lib/package.json", r#"{"name":"tips-cards","files":["a.js","notes.md"]}"#).await;
        l.released().await;
        l
    }

    async fn only_the_package(&self, on: bool) {
        self.e.publish_package_switch(self.id, on, true).await.unwrap();
    }

    async fn page(&self) -> domain::libraries::Package {
        self.e.libraries_of("tips").await.unwrap().package.unwrap()
    }
}

fn cards(version: &str) -> There {
    let file = format!("tips-cards-{version}.tgz");
    (format!("v{version}"), false, vec![(file.clone(), "uploaded".into()), (format!("{file}.sha256"), "uploaded".into())])
}

fn whole(version: &str) -> There {
    let file = format!("tips-{version}.tgz");
    (format!("v{version}"), false, vec![(file.clone(), "uploaded".into()), (format!("{file}.sha256"), "uploaded".into())])
}

#[tokio::test]
#[ignore = "needs a database"]
async fn tests_with_a_stand_in_for_github_cover_a_finished_change_becomes_a_version_and_a_release_a_stopped_upload_goes_on_a_number_is_never_used_twice_and_nothing_is_sent_before_the_yes() {
    let l = Library::new("publishing", "Splits a tip.\n").await;
    assert_eq!(l.numbers().await, ["0.0.1"]);
    l.released().await;
    assert_eq!(l.numbers().await, ["0.0.1"], "nothing changed, so no new number");

    // Nothing before the yes.
    assert_eq!(l.publish().await, None);
    assert!(l.private() && l.there().is_empty() && !l.w.t.join("packed").exists());

    l.e.publish_package_switch(l.id, true, false).await.unwrap();
    assert_eq!(l.publish().await, None);
    assert!(!l.private());
    assert_eq!(l.there(), [whole("0.0.1")]);

    // A finished change, and an upload that stops half way.
    l.change("export default 2;\n").await;
    l.w.switch("stops", true);
    assert!(l.publish().await.unwrap().contains("tries again"));
    assert_eq!(l.there()[1], ("v0.0.2".into(), true, vec![("tips-0.0.2.tgz".into(), "starter".into())]));
    let first = l.e.store.numbered(l.id).await.unwrap()[0].package_sha256.clone();
    l.w.switch("stops", false);
    assert_eq!(l.publish().await, None);
    assert_eq!(l.there(), [whole("0.0.1"), whole("0.0.2")]);
    assert_eq!(l.e.store.numbered(l.id).await.unwrap()[0].package_sha256, first);

    // A number is never used twice, also when the content is as it was before.
    l.change("export default 1;\n").await;
    assert_eq!(l.numbers().await, ["0.0.1", "0.0.2", "0.0.3"]);
    assert_eq!(l.publish().await, None);
    // And a file that is there with other content stays as it is.
    l.change("export default 4;\n").await;
    let at = l.w.at("test-person/tips").join("releases.json");
    let mut all: Vec<Value> = serde_json::from_str(&std::fs::read_to_string(&at).unwrap()).unwrap();
    all.push(json!({"id": 9, "tag_name": "v0.0.4", "draft": true, "assets": [{"id": 7, "name": "tips-0.0.4.tgz", "state": "uploaded", "digest": "sha256:other"}]}));
    std::fs::write(&at, serde_json::to_string(&all).unwrap()).unwrap();
    assert!(l.publish().await.unwrap().contains("other content"));
    assert_eq!(l.there()[3], ("v0.0.4".into(), true, vec![("tips-0.0.4.tgz".into(), "uploaded".into())]));

    // A finished version raises the middle number, and the next change the last one.
    let main = must(&l.w.repo, &["rev-parse", "main"]).await.unwrap();
    let id = l.e.store.made_release(l.id, Number(0, 1, 0)).await.unwrap();
    l.e.store.finish_release(id, "A version", Some(&main), None).await.unwrap();
    l.released().await;
    // The one that cannot go is still said, and does not hold the newer one up.
    assert!(l.publish().await.unwrap().contains("0.0.4"));
    assert_eq!(l.there().last(), Some(&whole("0.1.0")));
    l.change("export default 5;\n").await;
    assert_eq!(l.numbers().await.last().map(String::as_str), Some("0.1.1"));

    // Personal data anywhere in the history: nothing is made public, and the person is told.
    let address = format!("ada{}company.com", '\u{40}');
    let l = Library::new("publishing_held", &format!("Ask {address}\n")).await;
    l.w.commit("lib/notes.md", "Ask nobody.\n").await;
    l.released().await;
    l.e.publish_package_switch(l.id, true, false).await.unwrap();
    let why = l.publish().await.unwrap();
    assert!(why.contains("an email address in lib/notes.md") && !why.contains(&address), "{why}");
    assert!(l.private() && l.there().is_empty());
}

#[tokio::test]
#[ignore = "needs a database"]
async fn petal_itself_is_published_with_the_licences_of_its_fonts() {
    let petal = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../web/node_modules/petal");
    let l = Library::with("publishing_petal", "Parts.\n", Some(&petal)).await;
    l.e.publish_package_switch(l.id, true, false).await.unwrap();
    assert_eq!(l.publish().await, None);
    assert!(!l.private());
    assert_eq!(l.there(), [whole("0.0.1")]);
    let listed = Command::new("tar").arg("-tzf").arg(l.w.t.join("packed/0.0.1/tips-0.0.1.tgz")).output().unwrap();
    let listed = String::from_utf8(listed.stdout).unwrap();
    assert!(listed.contains("package/fonts/LICENSE-averia-sans-libre") && listed.contains("package/fonts/LICENSE-averia-serif-libre"), "{listed}");

    // Its copy, public now, is searched for everything too, and goes on.
    l.change("export default 2;\n").await;
    assert_eq!(l.publish().await, None);
    assert_eq!(l.there(), [whole("0.0.1"), whole("0.0.2")]);

    // An address anywhere else is still found, also beside the notice in such a file.
    let address = format!("ada{}company.com", '\u{40}');
    let font = "lib/fonts/LICENSE-averia-sans-libre";
    let licence = std::fs::read_to_string(petal.join("fonts/LICENSE-averia-sans-libre")).unwrap();
    l.w.commit(font, &format!("{licence}\nWrite to {address}\n")).await;
    let main = l.w.commit("lib/ui/note.txt", &format!("Copyright (c) 2026, Ada ({address})\n")).await;
    let found = tried_scan(&l.w, &main).await;
    assert_eq!(found, [format!("an email address in {font}"), "an email address in lib/ui/note.txt".into()]);
    let shop = Stand(&l.w);
    let library = shared(&l.w.repo, &main).await.unwrap();
    let mut packed: Vec<_> = shop.pack(&main, &library, "9.0.0").await.unwrap().1.into_iter().map(|f| f.file.unwrap()).collect();
    packed.sort();
    assert_eq!(packed, ["fonts/LICENSE-averia-sans-libre", "ui/note.txt"]);
}

async fn tried_scan(w: &World, main: &str) -> Vec<String> {
    let mut found: Vec<String> = w.scan(main, None, true).await.unwrap().into_iter().map(|f| format!("{} in {}", f.kind, f.file.unwrap())).collect();
    found.sort();
    found
}

#[tokio::test]
#[ignore = "needs a database"]
async fn a_find_the_person_says_is_fine_no_longer_stops_the_publishing_of_a_library() {
    let address = format!("ada{}company.com", '\u{40}');
    let l = Library::new("publishing_fine", &format!("Ask {address}\n")).await;
    l.w.commit("LICENSE", &format!("Write to {address}\nor to {address} again\n")).await;
    l.released().await;
    l.e.publish_package_switch(l.id, true, false).await.unwrap();
    let find = |file: &str, places: usize| ("an email address".to_owned(), Some(file.to_owned()), places);
    let listed = async || l.page().await.found.into_iter().map(|f| (f.kind, f.file, f.ids.len())).collect::<Vec<_>>();
    let ids = async || l.page().await.found.into_iter().flat_map(|f| f.ids).collect::<Vec<_>>();

    // The packed file is searched first.
    assert!(l.publish().await.unwrap().contains("The packed file of"));
    assert_eq!(listed().await, [find("notes.md", 1)]);
    // Only what is listed can be allowed.
    l.e.allow_package_finds(l.id, &["made-up".to_owned()]).await.unwrap();
    assert!(l.e.store.mirror(l.id).await.unwrap().allowed.is_empty() && l.page().await.note.is_some());
    l.e.allow_package_finds(l.id, &ids().await).await.unwrap();
    assert_eq!((listed().await, l.page().await.note), (vec![], None));

    // Then the history: two places in one file are one line.
    assert!(l.publish().await.unwrap().contains("Its history has an email address in LICENSE"));
    assert_eq!(listed().await, [find("LICENSE", 2)]);
    assert!(l.private() && l.there().is_empty());
    l.e.allow_package_finds(l.id, &ids().await).await.unwrap();
    assert_eq!(l.publish().await, None);
    assert!(!l.private() && !l.there().is_empty() && listed().await.is_empty());
}

#[tokio::test]
#[ignore = "needs a database"]
async fn what_the_person_allowed_in_the_product_is_allowed_in_its_packed_file() {
    let l = Library::new("publishing_allowed", &format!("Ask ada{}company.com\n", '\u{40}')).await;
    l.e.publish_package_switch(l.id, true, false).await.unwrap();
    assert!(l.publish().await.unwrap().contains("The packed file of 0.0.1 has an email address in notes.md"));
    let main = must(&l.w.repo, &["rev-parse", "main"]).await.unwrap();
    let mut m = l.e.store.mirror(l.id).await.unwrap();
    m.state.0.found = l.w.scan(&main, None, true).await.unwrap().into_iter().map(|f| f.id).collect();
    l.e.store.save_mirror(l.id, &m).await.unwrap();
    l.e.store.allow_github(l.id).await.unwrap();
    assert_eq!(l.publish().await, None);
    assert_eq!(l.there(), [whole("0.0.1")]);
}

#[tokio::test]
#[ignore = "needs a database"]
async fn a_number_of_the_package_never_touches_what_the_person_planned() {
    let l = Library::new("publishing_planned", "Splits a tip.\n").await;
    let s = &l.e.store;
    let versions = async || s.releases(l.id).await.unwrap().into_iter().map(|r| (r.name, r.released_at.is_some(), r.tickets)).collect::<Vec<_>>();
    assert_eq!(versions().await, [], "a number of the package alone is no version of the product");
    let planned = s.add_release(l.id, "0.0.2", "My planned fixes").await.unwrap();
    let ticket = s.add_ticket(&NewTicket { product: "TIP".into(), title: "Still open".into(), release_id: Some(planned), ..NewTicket::default() }, "person").await.unwrap();
    l.change("export default 2;\n").await;
    s.place_releases(l.id).await.unwrap();
    assert_eq!(l.numbers().await, ["0.0.1", "0.0.2", "0.0.3"]);
    assert_eq!(versions().await, [("0.0.2".to_owned(), false, 1)]);
    assert_eq!(s.ticket(ticket).await.unwrap().release_id, Some(planned));
    assert_eq!(s.known(l.id).await.unwrap().releases, [(planned, "0.0.2".to_owned())]);

    // It can still be changed, and come out. The package goes on from its own newest number.
    assert!(s.add_release(l.id, "0.0.3", "").await.unwrap_err().to_string().contains("package already has"));
    let edit = store::versions::ReleaseEdit { description: Some("Fixes".into()), ..Default::default() };
    s.edit_release(planned, &edit).await.unwrap();
    let main = must(&l.w.repo, &["rev-parse", "main"]).await.unwrap();
    s.finish_release(planned, "Fixed", Some(&main), None).await.unwrap();
    l.released().await;
    assert_eq!(l.numbers().await, ["0.0.1", "0.0.2", "0.0.3"]);
    l.change("export default 3;\n").await;
    assert_eq!(l.numbers().await, ["0.0.1", "0.0.2", "0.0.3", "0.0.4"]);
    let card = s.products().await.unwrap().remove(0);
    assert_eq!(card.version.as_deref(), Some("0.0.2"));

    // A version mandalia makes passes over the package's numbers.
    let made = s.made_release(l.id, Number(0, 0, 3)).await.unwrap();
    assert_eq!(s.release(made).await.unwrap().name, "0.0.5");
}

/// Shop, which holds a copy of what Tips shares now, and what its ticket and its builder are told.
struct User<'a>(&'a Library, Product);

impl User<'_> {
    async fn new(l: &Library) -> User<'_> {
        let repo = l.e.repo("shop");
        must(&l.w.t, &["init", "-q", "-b", "main", path(&repo).unwrap()]).await.unwrap();
        let user = User(l, l.e.store.adopt_product("SHO", "shop", "Shop", &User::put(l).await, true).await.unwrap());
        user.runs().await;
        user
    }

    /// Its copy becomes what Tips shares now.
    async fn put(l: &Library) -> String {
        let repo = l.e.repo("shop");
        let _ = std::fs::remove_dir_all(repo.join("vendor"));
        std::fs::create_dir_all(repo.join("vendor")).unwrap();
        assert!(Command::new("cp").arg("-r").arg(l.w.t.join("work/lib")).arg(repo.join("vendor/tips")).status().unwrap().success());
        std::fs::write(repo.join("mandalia.json"), format!(r#"{{"schema":1,"libraries":["tips"],{RUN}"#)).unwrap();
        must(&repo, &["add", "-A"]).await.unwrap();
        must(&repo, &["commit", "-q", "--allow-empty", "-m", "work"]).await.unwrap();
        must(&repo, &["rev-parse", "HEAD"]).await.unwrap()
    }

    async fn runs(&self) {
        let main = must(&self.0.e.repo("shop"), &["rev-parse", "main"]).await.unwrap();
        self.0.e.store.main_commit(self.1.id, &main).await.unwrap();
        self.0.e.store.released(self.1.id, &main, false).await.unwrap();
    }

    /// Its open update ticket after a look, with the version that is for.
    async fn ticket(&self) -> Option<(store::Ticket, String)> {
        self.0.e.update_libraries().await.unwrap();
        let open = self.0.e.store.updates().await.unwrap().into_iter().rfind(|t| t.status != domain::Status::Done)?;
        let version = open.takes_tree.clone().unwrap();
        Some((open, version))
    }

    async fn told_of_a_package(&self) -> bool {
        self.0.e.library_brief("shop").await.unwrap().contains("- tips is a package: ")
    }
}

#[tokio::test]
#[ignore = "needs a database"]
async fn a_library_whose_publishing_is_stopped_leaves_copies_as_they_are() {
    let l = Library::new("publishing_stopped", "Splits a tip.\n").await;
    l.e.publish_package_switch(l.id, true, false).await.unwrap();
    assert_eq!(l.publish().await, None);
    let user = User::new(&l).await;

    // Published: the copy moves to the number. The person stops it, and the ticket has nothing to do.
    let (t, version) = user.ticket().await.unwrap();
    assert_eq!((version.as_str(), t.title.as_str()), ("0.0.1", "Update Tips to the latest version"));
    assert!(user.told_of_a_package().await && !l.e.move_is_off(&t, &user.1, "tips").await.unwrap());
    l.e.publish_package_switch(l.id, false, false).await.unwrap();
    assert!(!user.told_of_a_package().await);
    assert!(l.e.move_is_off(&t, &user.1, "tips").await.unwrap(), "also when a builder is at it");
    assert!(user.ticket().await.is_none());

    // Changed and numbered, not sent: nothing is put into the copy.
    l.change("export default 2;\n").await;
    assert_eq!(l.numbers().await, ["0.0.1", "0.0.2"]);
    assert!(user.ticket().await.is_none() && !user.told_of_a_package().await);
    // Published again, and 0.0.2 is not there yet: the copy is the one of 0.0.1, so it moves there.
    l.e.publish_package_switch(l.id, true, false).await.unwrap();
    assert_eq!(user.ticket().await.unwrap().1, "0.0.1");
    // Once the next is out, the same ticket is for that number.
    assert_eq!(l.publish().await, None);
    assert_eq!(user.ticket().await.unwrap().1, "0.0.2");
    assert!(user.told_of_a_package().await);

    // It has the package, and the publishing stops: it stays on it and is told where it is.
    let at = l.e.repo("shop");
    std::fs::remove_dir_all(at.join("vendor")).unwrap();
    std::fs::write(at.join("mandalia.json"), format!(r#"{{"schema":1,{RUN}"#)).unwrap();
    std::fs::write(at.join("package.json"), r#"{"dependencies":{"tips":"https://github.com/test-person/tips/releases/download/v0.0.2/tips-0.0.2.tgz"}}"#).unwrap();
    must(&at, &["add", "-A"]).await.unwrap();
    must(&at, &["commit", "-q", "-m", "work"]).await.unwrap();
    user.runs().await;
    l.e.publish_package_switch(l.id, false, false).await.unwrap();
    l.change("export default 4;\n").await;
    assert!(user.ticket().await.is_none() && user.told_of_a_package().await);
}

#[tokio::test]
#[ignore = "needs a database"]
async fn published_as_only_the_package_a_number_is_a_release_of_the_package_s_own_public_repository_and_the_product_s_repository_stays_private() {
    let l = Library::with_cards("only_package").await;
    l.only_the_package(true).await;
    assert_eq!(l.publish().await, None);
    assert!(l.private() && l.there().is_empty(), "the product's repository is as before");
    assert_eq!(l.w.about("tips-cards")["private"], json!(false));
    assert_eq!(l.releases_of("tips-cards"), [cards("0.0.2")]);
    // It holds a README and nothing of the product's code or history.
    let there = l.w.at("test-person/tips-cards");
    assert_eq!(must(&there, &["ls-tree", "-r", "--name-only", "main"]).await.unwrap(), "README.md");
    assert_eq!(must(&there, &["rev-list", "--all", "--count"]).await.unwrap(), "1");
    let page = l.page().await;
    assert!(page.only && !page.open);
    assert_eq!(page.url.as_deref(), Some("https://github.com/test-person/tips-cards/releases"));

    // The next number goes to the same repository. Stopped, it stays and gets no more.
    l.change("export default 2;\n").await;
    assert_eq!(l.publish().await, None);
    l.only_the_package(false).await;
    l.change("export default 3;\n").await;
    assert_eq!(l.publish().await, None);
    assert_eq!(l.releases_of("tips-cards"), [cards("0.0.2"), cards("0.0.3")]);
    assert_eq!(l.w.about("tips-cards")["private"], json!(false));

    // Asked again, for the whole product: from then on the releases are the product's own.
    l.e.publish_package_switch(l.id, true, false).await.unwrap();
    assert_eq!(l.publish().await, None);
    assert!(!l.private());
    assert_eq!(l.there(), [cards("0.0.4")]);
    assert_eq!(l.releases_of("tips-cards").len(), 2);
    let page = l.page().await;
    assert!(!page.only && page.open);
    assert_eq!(page.url.as_deref(), Some("https://github.com/test-person/tips/releases"));

    // A repository of that name that someone else made is left alone.
    let l = Library::new("only_package_taken", "Splits a tip.\n").await;
    l.e.store.keep("github", Some(&json!({ "account": "test-person", "place": "test-person" }))).await.unwrap();
    l.only_the_package(true).await;
    assert!(l.publish().await.unwrap().contains("mandalia did not make it"));
    assert!(l.private() && l.there().is_empty());
}

/// The usual state: the newest number is out already when the person changes the way.
#[tokio::test]
#[ignore = "needs a database"]
async fn whether_a_repository_is_public_is_what_github_says_and_not_what_was_published() {
    let l = Library::new("public_or_not", "Splits a tip.\n").await;
    let look = async || {
        l.e.look_whether_public(&l.w, &l.product().await).await.unwrap();
        l.product().await.github_public
    };
    assert!(!look().await);
    // Made public, and the one version refused: nothing is out, yet anyone can read it.
    let releases = l.w.at("test-person/tips").join("releases.json");
    let other = json!([{"id": 9, "tag_name": "v0.0.1", "draft": true, "assets": [{"id": 7, "name": "tips-0.0.1.tgz", "state": "uploaded", "digest": "sha256:other"}]}]);
    std::fs::write(releases, other.to_string()).unwrap();
    l.e.publish_package_switch(l.id, true, false).await.unwrap();
    *crate::locked(&l.e.github.asked_public) = Some(Instant::now());
    assert!(l.publish().await.unwrap().contains("other content"));
    assert!(crate::locked(&l.e.github.asked_public).is_none(), "asked again right after publishing");
    assert!(look().await);
    let page = l.page().await;
    assert!(!page.open && page.published.is_none());
    // The person stops publishing and the copy, then makes it private on GitHub, and public again.
    l.e.publish_package_switch(l.id, false, false).await.unwrap();
    l.e.store.switch_github(l.id, false, crate::github::GONE).await.unwrap();
    assert!(l.product().await.github_public);
    let about = l.w.at("test-person/tips").join("stand-in.json");
    for private in [true, false] {
        let mut said = l.w.about("tips");
        said["private"] = json!(private);
        std::fs::write(&about, said.to_string()).unwrap();
        assert_eq!(look().await, !private);
    }
    // Without an answer what was known stays. One that GitHub no longer shows is not public.
    l.w.switch("offline", true);
    assert!(l.e.look_whether_public(&l.w, &l.product().await).await.is_err());
    assert!(l.product().await.github_public);
    l.w.switch("offline", false);
    std::fs::remove_dir_all(l.w.at("test-person/tips")).unwrap();
    assert!(!look().await);
}

#[tokio::test]
#[ignore = "needs a database"]
async fn a_change_of_way_is_carried_out_at_once_for_the_number_that_is_published_already() {
    let first = async |l: &Library| l.e.store.numbered(l.id).await.unwrap().swap_remove(0);
    let l = Library::with_cards("way_to_whole").await;
    l.only_the_package(true).await;
    assert_eq!(l.publish().await, None);
    l.only_the_package(false).await;
    l.e.publish_package_switch(l.id, true, false).await.unwrap();
    // Until it is done, the page names the place where the number is.
    let page = l.page().await;
    assert!(!page.only && !page.open && page.published.as_deref() == Some("0.0.2"));
    assert_eq!(page.url.as_deref(), Some("https://github.com/test-person/tips-cards/releases"));
    assert_eq!(l.publish().await, None);
    assert!(!l.private(), "the whole product is public without waiting for another version");
    assert_eq!(l.there(), [cards("0.0.2")]);
    assert_eq!(l.releases_of("tips-cards"), [cards("0.0.2")], "what was there stays");
    let page = l.page().await;
    assert!(!page.only && page.open);
    assert_eq!(page.url.as_deref(), Some("https://github.com/test-person/tips/releases"));
    // Its address for products is the first one, and it is not sent a third time.
    let r = first(&l).await;
    assert_eq!((r.package_repo.as_deref(), r.package_also), (Some("test-person/tips-cards"), true));
    let sent = r.package_sent_at;
    assert_eq!(l.publish().await, None);
    assert_eq!(first(&l).await.package_sent_at, sent);
    // And back: the number is in both places, so nothing waits.
    l.only_the_package(true).await;
    assert_eq!(l.publish().await, None);
    assert_eq!(first(&l).await.package_sent_at, sent);
    let page = l.page().await;
    assert!(page.only && page.open, "what became public is still said to be");
    assert_eq!(page.url.as_deref(), Some("https://github.com/test-person/tips-cards/releases"));

    // The other direction: from the whole product to only the package.
    let l = Library::with_cards("way_to_package").await;
    l.e.publish_package_switch(l.id, true, false).await.unwrap();
    assert_eq!(l.publish().await, None);
    assert_eq!(l.there(), [cards("0.0.2")]);
    l.only_the_package(true).await;
    let page = l.page().await;
    assert!(page.only && page.open);
    assert_eq!(page.url.as_deref(), Some("https://github.com/test-person/tips/releases"));
    assert_eq!(l.publish().await, None);
    assert_eq!(l.releases_of("tips-cards"), [cards("0.0.2")], "the package's repository is made and has the number");
    assert_eq!(l.there(), [cards("0.0.2")]);
    let page = l.page().await;
    assert!(page.only && page.open && !l.private());
    assert_eq!(page.url.as_deref(), Some("https://github.com/test-person/tips-cards/releases"));
    let r = first(&l).await;
    assert_eq!((r.package_repo, r.package_also), (None, true));
    // A number after the change goes to the new place alone.
    l.change("export default 2;\n").await;
    assert_eq!(l.publish().await, None);
    assert_eq!(l.releases_of("tips-cards"), [cards("0.0.2"), cards("0.0.3")]);
    assert_eq!(l.there(), [cards("0.0.2")]);
}

#[tokio::test]
#[ignore = "needs a database"]
async fn a_key_in_the_product_s_history_does_not_stop_only_the_package_a_key_in_the_packed_file_does() {
    let l = Library::with_cards("only_package_key").await;
    let key = format!("gh{}_{}", "p", "Ab1".repeat(12));
    l.w.commit("keys.txt", &format!("{key}\n")).await;
    let main = l.w.commit("keys.txt", "gone\n").await;
    l.e.store.main_commit(l.id, &main).await.unwrap();
    // The private copy is held back and asks about it, so GitHub never gets this main.
    let about = About { name: "tips", folder: "tips", account: "test-person", place: "test-person", purpose: "Tips", tags: &[] };
    let mut m = l.e.store.mirror(l.id).await.unwrap();
    let (ask, why) = tried(&l.w, &l.w.repo, &about, &mut m, &main, true, Utc::now()).await.unwrap().unwrap();
    l.e.store.save_mirror(l.id, &m).await.unwrap();
    l.e.store.github_question(l.id, &ask, &why).await.unwrap();
    l.only_the_package(true).await;
    assert!(l.e.store.publishers().await.unwrap().iter().any(|p| p.id == l.id));
    l.e.store.released(l.id, &main, false).await.unwrap();
    crate::libraries::keep_released(&l.w.repo, &main).await.unwrap();
    assert_eq!(l.publish().await, None);
    assert_eq!(l.releases_of("tips-cards"), [cards("0.0.2")]);
    assert!(l.private());

    let main = l.w.commit("lib/a.js", &format!("export default \"{key}\";\n")).await;
    l.e.store.main_commit(l.id, &main).await.unwrap();
    l.e.store.released(l.id, &main, false).await.unwrap();
    crate::libraries::keep_released(&l.w.repo, &main).await.unwrap();
    l.e.number_package(&l.product().await).await.unwrap();
    let why = l.publish().await.unwrap();
    assert!(why.starts_with("The packed file of 0.0.3 has") && why.contains("a.js") && !why.contains(&key), "{why}");
    assert_eq!(l.releases_of("tips-cards"), [cards("0.0.2")]);
}

#[tokio::test]
#[ignore = "needs a database"]
async fn a_product_that_names_the_package_s_release_address_gets_the_next_number_by_itself() {
    let l = Library::with_cards("only_package_user").await;
    l.only_the_package(true).await;
    assert_eq!(l.publish().await, None);
    let user = User::new(&l).await;
    let at = l.e.repo("shop");
    let address = |v: &str| format!("https://github.com/test-person/tips-cards/releases/download/v{v}/tips-cards-{v}.tgz");
    std::fs::remove_dir_all(at.join("vendor")).unwrap();
    std::fs::write(at.join("mandalia.json"), format!(r#"{{"schema":1,{RUN}"#)).unwrap();
    std::fs::write(at.join("package.json"), format!(r#"{{"dependencies":{{"tips-cards":"{}"}}}}"#, address("0.0.2"))).unwrap();
    must(&at, &["add", "-A"]).await.unwrap();
    must(&at, &["commit", "-q", "-m", "work"]).await.unwrap();
    user.runs().await;
    assert!(user.ticket().await.is_none() && user.told_of_a_package().await);
    let main = must(&at, &["rev-parse", "main"]).await.unwrap();
    assert!(l.e.uses_package(&user.1, &main).await.unwrap());

    // A number that waits is not given to anyone yet.
    l.change("export default 2;\n").await;
    assert!(user.ticket().await.is_none());
    assert!(l.e.library_brief("shop").await.unwrap().contains(&address("0.0.2")));

    assert_eq!(l.publish().await, None);
    let (t, version) = user.ticket().await.unwrap();
    assert_eq!(version, "0.0.3");
    let head = l.e.take_library(&t, &user.1, "tips").await.unwrap().unwrap();
    assert!(text_at(&at, &head, "package.json").await.unwrap().contains(&address("0.0.3")));

    // Switched off, it stays on the package and is told where it is, and no new product comes to it.
    l.only_the_package(false).await;
    assert!(user.told_of_a_package().await);
    assert!(!l.e.library_brief("new").await.unwrap().contains("tips is a package"));

    // Published whole after that, its old address is still known as this library's.
    l.e.publish_package_switch(l.id, true, false).await.unwrap();
    l.change("export default 3;\n").await;
    assert_eq!(l.publish().await, None);
    assert_eq!(user.ticket().await.unwrap().1, "0.0.4");
    assert!(l.e.library_brief("shop").await.unwrap().contains("https://github.com/test-person/tips/releases/download/v0.0.4/tips-cards-0.0.4.tgz"));
}

/// Gives the packed file the way GitHub does: the address sends the download on to another.
const SERVER: &str = r#"
const { createServer } = require("node:http");
const { readFileSync } = require("node:fs");
const s = createServer((q, r) => {
  if (q.url.startsWith("/blob")) r.end(readFileSync(process.argv[1]));
  else r.writeHead(302, { location: `/blob?sig=${Math.random()}` }).end();
});
s.listen(0, "127.0.0.1", () => console.log(s.address().port));
"#;

/// Ended with the test, however it ends.
struct Server(std::process::Child, u16);

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn serve(file: &Path) -> Server {
    use std::io::BufRead;
    let mut child = Command::new("node").args(["-e", SERVER]).arg(file).stdout(std::process::Stdio::piped()).spawn().unwrap();
    let mut line = String::new();
    std::io::BufReader::new(child.stdout.take().unwrap()).read_line(&mut line).unwrap();
    Server(child, line.trim().parse().unwrap())
}

#[tokio::test]
#[ignore = "needs a database"]
async fn a_product_with_such_a_package_in_package_json_installs_is_checked_without_network_and_builds_again_without_internet() {
    git::prepare().await.unwrap();
    let base = std::env::temp_dir().join(format!("mandalia-package-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let write = |file: &str, text: &str| {
        std::fs::create_dir_all(base.join(file).parent().unwrap()).unwrap();
        std::fs::write(base.join(file), text).unwrap();
    };
    let e = engine("packaged_product", &base).await;

    // Its installing may fetch from GitHub, and only for a package that is known.
    write("template/package.json", r#"{"dependencies":{"petal":"https://github.com/ww-tools/petal/releases/download/v0.2.0/petal-0.2.0.tgz"}}"#);
    let repo = e.repo("shop");
    must(&base, &["init", "-q", "-b", "main", path(&repo).unwrap()]).await.unwrap();
    let commit = async |dependency: &str| {
        std::fs::write(repo.join("package.json"), format!(r#"{{"dependencies":{{"x":"{dependency}"}}}}"#)).unwrap();
        std::fs::write(repo.join("mandalia.json"), format!(r#"{{"schema":1,{RUN}"#)).unwrap();
        must(&repo, &["add", "-A"]).await.unwrap();
        must(&repo, &["commit", "-q", "--allow-empty", "-m", "work"]).await.unwrap();
        must(&repo, &["rev-parse", "HEAD"]).await.unwrap()
    };
    let plain = commit("1.0.0").await;
    let p = e.store.adopt_product("SHO", "shop", "Shop", &plain, true).await.unwrap();
    e.let_fetch(7, &p, &plain).await.unwrap();
    assert!(!e.fetches_packages(7, p.id, false).await.unwrap());
    for unknown in ["https://github.com/someone/else/releases/download/v1.0.0/x-1.0.0.tgz", "https://github.com/ww-tools/petal/archive/main.tar.gz"] {
        let c = commit(unknown).await;
        must(&repo, &["update-ref", "refs/heads/main", &plain]).await.unwrap();
        e.let_fetch(7, &p, &c).await.unwrap();
        assert!(!e.fetches_packages(7, p.id, false).await.unwrap(), "{unknown}");
        must(&repo, &["update-ref", "refs/heads/main", &c]).await.unwrap();
        must(&repo, &["reset", "-q", "--hard", &plain]).await.unwrap();
    }
    let uses = commit("https://github.com/ww-tools/petal/releases/download/v0.3.0/petal-0.3.0.tgz").await;
    e.let_fetch(7, &p, &uses).await.unwrap();
    assert!(e.fetches_packages(7, p.id, false).await.unwrap() && !e.fetches_packages(8, p.id, false).await.unwrap());

    // With npm itself, and the step's own script.
    write("kit/lib/package.json", r#"{"name":"kit","type":"module","exports":"./a.js"}"#);
    write("kit/lib/a.js", "export default 1;\n");
    std::fs::create_dir_all(base.join("out-kit")).unwrap();
    let cache = base.join("cache");
    let env = [("npm_config_cache", path(&cache).unwrap())];
    let script = format!("{STEP}/pack.mjs");
    let o = node(&[&script, "pack", path(&base.join("kit")).unwrap(), path(&base.join("out-kit")).unwrap(), "lib", "0.2.0", "kit-0.2.0.tgz"], &env).await;
    assert!(o.ok, "{}", o.stderr);
    let server = serve(&base.join("out-kit/kit-0.2.0.tgz"));
    let address = format!("http://127.0.0.1:{}/o/kit/releases/download/v0.2.0/kit-0.2.0.tgz", server.1);
    write("workspace/package.json", &json!({ "name": "shop", "version": "1.0.0", "type": "module", "dependencies": { "kit": address } }).to_string());
    write("workspace/server.js", "import kit from 'kit';\nimport { createServer } from 'node:http';\ncreateServer((q, r) => r.end(String(kit))).listen(process.env.PORT);\n");
    // The lock file as a builder leaves it, made with a cache of its own.
    let workspace = base.join("workspace");
    let locked = run_with(
        "npm",
        &["install", "--package-lock-only", "--no-audit", "--no-fund", "--prefix", path(&workspace).unwrap()],
        &[("npm_config_cache", path(&base.join("builder")).unwrap())],
        Duration::from_secs(120),
    )
    .await
    .unwrap();
    assert!(locked.ok, "{}", locked.stderr);

    let at = base.to_str().unwrap();
    let mut step = std::fs::read_to_string(format!("{STEP}/check.mjs")).unwrap();
    for from in ["/workspace", "/in/", "/out/", "/tmp/data"] {
        for quote in ['"', '\u{60}'] {
            step = step.replace(&format!("{quote}{from}"), &format!("{quote}{at}{from}"));
        }
    }
    write("check.mjs", &step);
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let plan = json!({ "install": "npm ci --no-audit --no-fund", "checks": [{ "name": "uses it", "run": "node -e \"import('kit')\"" }], "tests": [], "commands": [], "health": { "command": "node server.js", "path": "/", "port": port } });
    write("in/checks.json", &plan.to_string());
    std::fs::create_dir_all(base.join("out")).unwrap();
    let phase = async |name: &str| {
        let o = node(&[path(&base.join("check.mjs")).unwrap(), name], &env).await;
        assert!(o.ok, "{name}: {}{}", o.stdout, o.stderr);
    };
    phase("install").await;
    // No network from here on: what gave the file is gone.
    drop(server);
    phase("check").await;
    std::fs::remove_dir_all(base.join("workspace/node_modules")).unwrap();
    phase("install").await;
    phase("check").await;
    let _ = std::fs::remove_dir_all(base);
}
