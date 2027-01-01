//! The product without the change: the old code with the branch's new tests. A named test that
//! passes there proves nothing.
use crate::git::{self, must};
use crate::steps::{Done, Ran, own, path};
use crate::{Engine, run::run};
use anyhow::{Context, Result, bail};
use domain::*;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{path::Path, time::Duration};
use store::{Attempt, Product, Ticket};
use tokio::{fs, io::AsyncWriteExt};

/// First sentence of the one time work is handed back. It is looked for in earlier attempts.
const HANDED_BACK: &str = "A new test passes without your change, so it proves nothing.";
/// First line of what a check leaves for the reviewer.
const FOR_REVIEW: &str = "Also passes without the change:";

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Verdict {
    Proven,
    HandBack(Vec<String>),
    TellReviewer(Vec<String>),
}

/// `passed` are the named tests that passed on the old code, `old` those of them that were in the
/// product before.
pub(crate) fn judge(passed: &[String], old: &[String], handed_back: bool) -> Verdict {
    let new: Vec<String> = passed.iter().filter(|n| !old.contains(n)).cloned().collect();
    if passed.is_empty() {
        Verdict::Proven
    } else if new.is_empty() || handed_back {
        Verdict::TellReviewer(passed.to_vec())
    } else {
        Verdict::HandBack(new)
    }
}

/// Which tests passed, from how the run ended and what it wrote. None means not known.
fn heard(ran: &Ran, report: Option<&str>, asked: &[String]) -> Option<Vec<String>> {
    if !matches!(ran, Ran::Exit(0)) {
        return None;
    }
    let passed: Vec<String> = serde_json::from_str(report?).ok()?;
    Some(asked.iter().filter(|n| passed.contains(n)).cloned().collect())
}

fn list(names: &[String]) -> String {
    names.iter().map(|n| format!("\n- {n}")).collect()
}

fn hand_back(names: &[String]) -> String {
    format!("{HANDED_BACK}{}\nMake it test what the ticket asks for, so that it fails on the old code. If it was only renamed, or the product did this already, say so in `summary`.", list(names))
}

/// The paragraph for the reviewer, from what the checks since `after` left.
pub(crate) fn for_reviewer(past: &[Attempt], after: i64) -> String {
    let note = past.iter().rev().filter(|x| x.kind == StepKind::Check && x.id > after).find_map(|x| x.detail.as_deref()?.strip_prefix(FOR_REVIEW));
    note.map_or(String::new(), |names| {
        format!(
            "\n## Tests that prove less than they should\n{}\nEach test named here also passes without the change, so judge yourself whether the criterion is met and whether the test tests it.\n",
            names.trim()
        )
    })
}

/// A test file by its place or its name.
fn is_test(file: &str) -> bool {
    let (folders, name) = file.rsplit_once('/').unwrap_or(("", file));
    folders.split('/').any(|f| matches!(f, "test" | "tests" | "__tests__" | "e2e")) || name.contains(".test.") || name.contains(".spec.")
}

/// Where the tests of a Rust source file begin.
fn tests_at(text: &str) -> Option<usize> {
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        if line.starts_with("#[cfg(test)]") {
            return Some(at);
        }
        at += line.len();
    }
    None
}

/// The old code of a Rust file with the new tests. None when the old file stays as it is.
fn with_new_tests(old: &str, new: &str) -> Option<String> {
    let tests = &new[tests_at(new)?..];
    let mut out = old[..tests_at(old).unwrap_or(old.len())].to_owned();
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    out.push_str(tests);
    Some(out)
}

async fn text(repo: &Path, commit: &str, file: &str) -> Result<String> {
    // Not `must`, which trims what it returns.
    let o = git::git(repo, &["show", &format!("{commit}:{file}")]).await?;
    if !o.ok {
        bail!("git show: {}", o.stderr.trim());
    }
    Ok(o.stdout)
}

/// Makes the product without the change in the new folder `to`: where the branch left main, with
/// the test files the branch added, changed or removed. Returns that commit and the tree of the mix.
/// Everything is put together in git's index first, so a link in the product cannot lead a write
/// outside the folder.
pub(crate) async fn mix(repo: &Path, head: &str, to: &Path) -> Result<(String, String)> {
    let base = must(repo, &["merge-base", "main", head]).await?;
    let up = to.parent().context("odd path")?;
    must(up, &["clone", "-q", "--no-hardlinks", "--no-checkout", path(repo)?, path(to)?]).await?;
    must(to, &["read-tree", &base]).await?;
    let changed = git::git(repo, &["diff", "--raw", "-z", "--no-renames", "--abbrev=64", &base, head]).await?;
    if !changed.ok {
        bail!("git diff: {}", changed.stderr.trim());
    }
    let (mut gone, mut put) = (vec![], vec![]);
    let mut parts = changed.stdout.split('\0');
    while let (Some(about), Some(file)) = (parts.next(), parts.next()) {
        let mut words = about.trim_start_matches(':').split(' ');
        let (Some(old_mode), Some(new_mode), Some(_), Some(new_id)) = (words.next(), words.next(), words.next(), words.next()) else { bail!("git diff gave an odd line") };
        if is_test(file) {
            match new_mode {
                "000000" => gone.push(file),
                _ => put.push((new_mode.to_owned(), new_id.to_owned(), file)),
            }
        } else if file.ends_with(".rs")
            && old_mode.starts_with("100")
            && new_mode.starts_with("100")
            && let Some(mixed) = with_new_tests(&text(repo, &base, file).await?, &text(repo, head, file).await?)
        {
            let tmp = to.join(".git/mixed");
            fs::write(&tmp, mixed).await?;
            let id = must(to, &["hash-object", "-w", "--no-filters", path(&tmp)?]).await?;
            put.push((old_mode.to_owned(), id, file));
        }
    }
    for file in gone {
        must(to, &["update-index", "--force-remove", "--", file]).await?;
    }
    for (mode, id, file) in put {
        must(to, &["update-index", "--add", "--replace", "--cacheinfo", &format!("{mode},{id},{file}")]).await?;
    }
    let tree = must(to, &["write-tree"]).await?;
    must(to, &["checkout-index", "-a", "-f"]).await?;
    Ok((base, tree))
}

/// Copies the fetched packages, so that nothing is downloaded again. Nothing built comes along.
pub(crate) async fn copy_packages(from: &Path, to: &Path) -> Result<()> {
    let inside = fs::canonicalize(to).await?;
    let mut folders = vec![from.to_path_buf()];
    while let Some(folder) = folders.pop() {
        let mut entries = fs::read_dir(&folder).await?;
        while let Some(e) = entries.next_entry().await? {
            // A link is not a folder here, so nothing is followed.
            if !e.file_type().await?.is_dir() || e.file_name() == ".git" {
                continue;
            }
            // What pip fetched lies in the product too; without it every Python test would fail there.
            if e.file_name() != "node_modules" && e.file_name() != ".python-packages" {
                folders.push(e.path());
                continue;
            }
            let target = to.join(e.path().strip_prefix(from)?);
            // Only where the old product has this folder too, and really inside it.
            let Some(Ok(parent)) = (match target.parent() {
                Some(p) => Some(fs::canonicalize(p).await),
                None => None,
            }) else {
                continue;
            };
            if parent.starts_with(&inside) && fs::symlink_metadata(&target).await.is_err() {
                let o = run("cp", &["-a", path(&e.path())?, path(&target)?], Duration::from_secs(300)).await?;
                anyhow::ensure!(o.ok, "cp: {}", o.stderr.trim());
            }
        }
    }
    Ok(())
}

/// Whether a test of this name was in the product's files before.
pub(crate) async fn was_there(repo: &Path, base: &str, name: &str) -> Result<bool> {
    // A Rust test is named with its modules; the file has only the last part.
    let word = name.rsplit("::").find(|p| !p.is_empty()).unwrap_or(name);
    let o = git::git(repo, &["grep", "-q", "-F", "-e", word, base]).await?;
    match o.code {
        Some(0) => Ok(true),
        Some(1) => Ok(false),
        _ => bail!("git grep: {}", o.stderr.trim()),
    }
}

impl Engine {
    /// Run after the checks of a ticket passed. Only a named test that passes on the old code is
    /// held against the work; whatever goes wrong here lets the ticket go on.
    pub(crate) async fn prove(&self, a: &Attempt, t: &Ticket, p: &Product, head: &str) -> Done {
        match self.try_prove(a, t, p, head).await {
            Ok(d) => d,
            Err(why) => {
                self.not_known(a, &format!("{why:#}")).await;
                Done::ok()
            }
        }
    }

    async fn not_known(&self, a: &Attempt, why: &str) {
        let line = format!("\nIt is not known whether the new tests prove something: {why}\n");
        let file = fs::OpenOptions::new().create(true).append(true).open(self.log_path(a.id)).await;
        let written = match file {
            Ok(mut f) => f.write_all(line.as_bytes()).await,
            Err(e) => Err(e),
        };
        if let Err(e) = written {
            eprintln!("attempt {}: {why} (and the log could not be written: {e})", a.id);
        }
    }

    async fn try_prove(&self, a: &Attempt, t: &Ticket, p: &Product, head: &str) -> Result<Done> {
        let mut tests: Vec<String> = t.criteria.iter().filter(|c| c.kind == CriterionKind::Test).filter_map(|c| c.run.clone()).collect();
        tests.sort_unstable();
        tests.dedup();
        if tests.is_empty() || t.reverts.is_some() {
            return Ok(Done::ok());
        }
        let past = self.store.attempts_of(t.id).await?;
        // Settled already since Claude last wrote something: joining in other work costs no second run.
        let written = past.iter().rev().find(|x| x.kind == StepKind::Build && x.model.is_some()).map_or(0, |x| x.id);
        if past.iter().any(|x| x.kind == StepKind::Check && x.outcome == Some(Outcome::Ok) && x.id > written && x.id > t.tried_since) {
            return Ok(Done::ok());
        }
        let repo = self.repo(p.home());
        let m = self.manifest(p, head).await?;
        let image = self.image_of(&m.tools);
        let plan = json!({ "test": m.test, "build": m.build, "tests": tests }).to_string();
        let used = self.used_versions(&m.uses).await?;
        let config: String = Sha256::digest(format!("before{plan}{image}{used}")).iter().map(|b| format!("{b:02x}")).collect();
        let uses = m.uses.clone();

        // A step left from before a restart may still be writing into these folders.
        let name = self.step_name(a.id);
        self.docker.remove(&name).await;
        self.folders(a).await?;
        let before = self.run_dir(a.id).join("before");
        let (base, tree) = mix(&repo, head, &before).await?;
        let saved = self.store.check_result(&tree, &config).await?.and_then(|(_, detail)| heard(&Ran::Exit(0), Some(&detail), &tests));
        let passed = match saved {
            Some(passed) => passed,
            None => {
                let checked = self.tree_dir(&must(&repo, &["rev-parse", &format!("{head}^{{tree}}")]).await?);
                copy_packages(&checked, &before).await?;
                own(&before).await?;
                self.put(a, "checks.json", &plan).await?;
                let mut s = self.step_spec(a, &format!("runs/{}/before", a.id), false, vec!["node".into(), "/opt/mandalia/check.mjs".into(), "before".into()]);
                if let Err(why) = self.equip(&mut s, &m.tools, Some(a)).await {
                    self.not_known(a, &format!("{why:#}")).await;
                    return Ok(Done::ok());
                }
                let a = &self.store.attempt(a.id).await?;
                if let Some(why) = self.start_beside(a, &mut s, &uses).await? {
                    self.not_known(a, &why).await;
                    return Ok(Done::ok());
                }
                self.starting_one(self.docker.start(&s)).await?;
                // Following starts the log afresh; what the checks said stays in front.
                let mut log = fs::read(self.log_path(a.id)).await.unwrap_or_default();
                let ran = self.follow_from(a.started_at, a, &name, |l| l.strip_prefix("::").map(str::to_owned)).await?;
                log.extend(fs::read(self.log_path(a.id)).await.unwrap_or_default());
                fs::write(self.log_path(a.id), log).await?;
                let report = fs::read_to_string(self.run_dir(a.id).join("out/before.json")).await.ok();
                let Some(passed) = heard(&ran, report.as_deref(), &tests) else {
                    let why = match ran {
                        Ran::NoMemory => "the computer ran out of memory.".to_owned(),
                        Ran::TooLong(why) => why,
                        Ran::Exit(code) => format!("the run stopped with code {code} and no result."),
                    };
                    self.not_known(a, &why).await;
                    return Ok(Done::ok());
                };
                self.store.save_check(&tree, &config, passed.is_empty(), &serde_json::to_string(&passed)?).await?;
                passed
            }
        };
        let mut old = vec![];
        for name in &passed {
            if was_there(&repo, &base, name).await? {
                old.push(name.clone());
            }
        }
        let handed_back = past.iter().any(|x| x.id > t.tried_since && x.kind == StepKind::Check && x.detail.as_deref().is_some_and(|d| d.starts_with(HANDED_BACK)));
        Ok(match judge(&passed, &old, handed_back) {
            Verdict::Proven => Done::ok(),
            Verdict::HandBack(names) => Done::work("check", hand_back(&names)),
            Verdict::TellReviewer(names) => {
                let mut d = Done::ok();
                d.end.detail = Some(format!("{FOR_REVIEW}{}", list(&names)));
                d
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn names(n: &[&str]) -> Vec<String> {
        n.iter().map(|n| (*n).to_owned()).collect()
    }

    /// A repository in a folder of its own, with `old` on main and `new` on the branch `t`.
    /// A file without text is removed by the branch.
    async fn repository(name: &str, old: &[(&str, &str)], new: &[(&str, Option<&str>)]) -> PathBuf {
        git::prepare().await.unwrap();
        let dir = std::env::temp_dir().join(format!("mandalia-before-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir).await;
        let repo = dir.join("repo");
        fs::create_dir_all(&repo).await.unwrap();
        must(&repo, &["init", "-q", "-b", "main"]).await.unwrap();
        let old: Vec<(&str, Option<&str>)> = old.iter().map(|(f, t)| (*f, Some(*t))).collect();
        commit(&repo, &old).await;
        must(&repo, &["checkout", "-q", "-b", "t"]).await.unwrap();
        commit(&repo, new).await;
        must(&repo, &["checkout", "-q", "main"]).await.unwrap();
        dir
    }

    async fn commit(repo: &Path, files: &[(&str, Option<&str>)]) {
        for (file, text) in files {
            let at = repo.join(file);
            fs::create_dir_all(at.parent().unwrap()).await.unwrap();
            match text {
                Some(text) => fs::write(at, text).await.unwrap(),
                None => fs::remove_file(at).await.unwrap(),
            }
        }
        must(repo, &["add", "-A"]).await.unwrap();
        must(repo, &["commit", "-q", "-m", "change"]).await.unwrap();
    }

    #[tokio::test]
    async fn the_old_code_gets_the_new_tests() {
        let lib = "pub fn a() -> u8 {\n    1\n}\n\n#[cfg(test)]\nmod tests {\n    // old\n}\n";
        let lib_new = "pub fn a() -> u8 {\n    2\n}\n\n#[cfg(test)]\nmod tests {\n    // new\n}\n";
        let dir = repository(
            "mix",
            &[("src/app.js", "old"), ("src/lib.rs", lib), ("src/bare.rs", "fn old() {}"), ("src/untested.rs", "fn old() {}\n"), ("src/__tests__/gone.js", "old"), ("e2e/changed.js", "old")],
            &[
                ("src/app.js", Some("new")),
                ("src/lib.rs", Some(lib_new)),
                ("src/bare.rs", Some("fn new() {}\n#[cfg(test)]\nmod tests {}\n")),
                ("src/untested.rs", Some("fn new() {}\n")),
                ("src/fresh.rs", Some("#[cfg(test)]\nmod tests {}\n")),
                ("src/__tests__/gone.js", None),
                ("e2e/changed.js", Some("new")),
                ("src/app.test.js", Some("added")),
                ("src/app.spec.ts", Some("added")),
                ("web/test/deep/one.js", Some("added")),
                ("tests/it.rs", Some("fn whole() {}\n")),
                ("latest/no.js", Some("added")),
            ],
        )
        .await;
        let repo = dir.join("repo");
        // Other people's work on main since the branch left it is not part of the old product.
        commit(&repo, &[("src/app.js", Some("someone else"))]).await;
        let to = dir.join("before");
        let (base, tree) = mix(&repo, "t", &to).await.unwrap();
        assert_eq!(base, must(&repo, &["rev-parse", "main~1"]).await.unwrap());
        assert_eq!(tree.len(), 40);

        let read = |f: &str| std::fs::read_to_string(to.join(f)).ok();
        assert_eq!(read("src/app.js").as_deref(), Some("old"));
        assert_eq!(read("src/lib.rs").unwrap(), "pub fn a() -> u8 {\n    1\n}\n\n#[cfg(test)]\nmod tests {\n    // new\n}\n");
        assert_eq!(read("src/bare.rs").unwrap(), "fn old() {}\n#[cfg(test)]\nmod tests {}\n");
        assert_eq!(read("src/untested.rs").unwrap(), "fn old() {}\n");
        assert_eq!(read("src/fresh.rs"), None);
        assert_eq!(read("src/__tests__/gone.js"), None);
        assert_eq!(read("e2e/changed.js").as_deref(), Some("new"));
        for added in ["src/app.test.js", "src/app.spec.ts", "web/test/deep/one.js", "tests/it.rs"] {
            assert!(read(added).is_some(), "{added}");
        }
        assert_eq!(read("latest/no.js"), None);

        // Packages come along; what was built does not.
        let checked = dir.join("checked");
        for f in ["node_modules/a/i.js", "node_modules/a/node_modules/b/i.js", "web/node_modules/c.js", "dist/page.html", "web/dist/page.html", "nowhere/node_modules/d.js"] {
            fs::create_dir_all(checked.join(f).parent().unwrap()).await.unwrap();
            fs::write(checked.join(f), "x").await.unwrap();
        }
        copy_packages(&checked, &to).await.unwrap();
        for there in ["node_modules/a/i.js", "node_modules/a/node_modules/b/i.js", "web/node_modules/c.js"] {
            assert!(to.join(there).exists(), "{there}");
        }
        for not in ["dist", "web/dist", "nowhere"] {
            assert!(!to.join(not).exists(), "{not}");
        }
        fs::remove_dir_all(dir).await.unwrap();
    }

    #[test]
    fn a_test_that_proves_nothing_is_handed_back_once() {
        let passed = names(&["adds up"]);
        assert_eq!(judge(&passed, &[], false), Verdict::HandBack(passed.clone()));
        assert_eq!(judge(&passed, &[], true), Verdict::TellReviewer(passed.clone()));
        let said = hand_back(&passed);
        assert!(said.starts_with(HANDED_BACK) && said.contains("adds up") && said.contains("`summary`"), "{said}");
    }

    #[test]
    fn only_a_pass_on_the_old_code_counts_against_the_work() {
        let asked = names(&["one", "two"]);
        // Failing, not compiling and not being found all leave a test out of the report.
        let none = heard(&Ran::Exit(0), Some("[]"), &asked).unwrap();
        assert_eq!(judge(&none, &[], false), Verdict::Proven);
        assert_eq!(heard(&Ran::Exit(0), Some(r#"["two","made up"]"#), &asked), Some(names(&["two"])));
        // A fault of the computer says nothing about the work, whatever was written.
        for ran in [Ran::NoMemory, Ran::TooLong("too long".into()), Ran::Exit(1), Ran::Exit(3), Ran::Exit(137)] {
            assert_eq!(heard(&ran, Some(r#"["one"]"#), &asked), None);
        }
        assert_eq!(heard(&Ran::Exit(0), None, &asked), None);
        assert_eq!(heard(&Ran::Exit(0), Some("half a rep"), &asked), None);
    }

    #[tokio::test]
    async fn a_test_that_was_there_before_is_not_new() {
        let dir = repository("old", &[("src/lib.rs", "fn adds_up() {}\n"), ("a.test.js", "test(\"it (really) works\")\n")], &[("new.test.js", Some("test(\"brand new\")\n"))]).await;
        let repo = dir.join("repo");
        let base = must(&repo, &["rev-parse", "main"]).await.unwrap();
        for (name, there) in [("sums::tests::adds_up", true), ("it (really) works", true), ("brand new", false)] {
            assert_eq!(was_there(&repo, &base, name).await.unwrap(), there, "{name}");
        }
        let passed = names(&["sums::tests::adds_up"]);
        assert_eq!(judge(&passed, &passed, false), Verdict::TellReviewer(passed.clone()));
        let both = names(&["sums::tests::adds_up", "brand new"]);
        assert_eq!(judge(&both, &passed, false), Verdict::HandBack(names(&["brand new"])));
        fs::remove_dir_all(dir).await.unwrap();
    }
}
