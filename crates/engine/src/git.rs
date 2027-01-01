//! Git. The person's settings, hooks and helpers are never used.
use crate::run::{Out, run_with};
use anyhow::{Context, Result, bail};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

/// Our own settings, in a file because git drops the ones on its command line for the half of a
/// fetch that reads another repository.
const SETTINGS: &str = "/tmp/mandalia.gitconfig";
/// Numbers this process's scratch files. A name made from what was asked for (a commit) is shared by
/// everyone who asks the same at once: one removes the file while another reads it.
static NEXT: AtomicUsize = AtomicUsize::new(0);

pub async fn prepare() -> Result<()> {
    Ok(tokio::fs::write(
        SETTINGS,
        "[safe]\n\tdirectory = *\n[core]\n\thooksPath = /dev/null\n\tfsmonitor = false\n\tquotePath = false\n[gc]\n\tauto = 0\n[protocol]\n\tallow = never\n[protocol \"file\"]\n\tallow = always\n",
    )
    .await?)
}

const ENV: &[(&str, &str)] = &[
    ("GIT_CONFIG_NOSYSTEM", "1"),
    ("GIT_CONFIG_GLOBAL", SETTINGS),
    ("GIT_TERMINAL_PROMPT", "0"),
    ("GIT_AUTHOR_NAME", "mandalia"),
    ("GIT_AUTHOR_EMAIL", "mandalia@localhost"),
    ("GIT_COMMITTER_NAME", "mandalia"),
    ("GIT_COMMITTER_EMAIL", "mandalia@localhost"),
];

pub async fn git(dir: &Path, args: &[&str]) -> Result<Out> {
    let d = dir.to_str().context("odd path")?;
    let mut a = vec!["-C", d];
    a.extend(args);
    run_with("git", &a, ENV, Duration::from_secs(120)).await
}

/// Writes the files of `tree` into the new folder `to`, exactly as they are kept.
pub async fn export(repo: &Path, tree: &str, to: &Path) -> Result<()> {
    let (from, at, index) = (repo.to_str().context("odd path")?, to.to_str().context("odd path")?, to.with_extension("index"));
    tokio::fs::create_dir_all(to).await?;
    // Its own list of files, so that steps started at once do not share one.
    let env = [ENV, &[("GIT_INDEX_FILE", index.to_str().context("odd path")?)]].concat();
    let work = format!("--work-tree={at}");
    for args in [&["read-tree", tree][..], &["checkout-index", "-a", "-f"]] {
        let o = run_with("git", &[&["-C", from, &work][..], args].concat(), &env, Duration::from_secs(120)).await?;
        if !o.ok {
            bail!("git {}: {}", args.first().unwrap_or(&""), o.stderr.trim());
        }
    }
    Ok(tokio::fs::remove_file(index).await?)
}

/// Git with a list of files of its own, so that nothing else is disturbed.
async fn with_index(repo: &Path, steps: &[&[&str]]) -> Result<String> {
    let index = std::env::temp_dir().join(format!("mandalia-index-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
    let env = [ENV, &[("GIT_INDEX_FILE", index.to_str().context("odd path")?)]].concat();
    let from = repo.to_str().context("odd path")?;
    // Named, since git takes a repository without a working copy for one only then.
    let dir = if repo.join(".git").exists() { "--git-dir=.git" } else { "--git-dir=." };
    let done = async {
        let mut said = String::new();
        for args in steps {
            let o = run_with("git", &[&["-C", from, dir][..], args].concat(), &env, Duration::from_secs(120)).await?;
            if !o.ok {
                bail!("git: {}", o.stderr.trim());
            }
            said = o.stdout.trim().to_owned();
        }
        Ok(said)
    }
    .await;
    let _ = tokio::fs::remove_file(&index).await;
    done
}

/// `commit`'s tree with these files, each with its mode and new text.
pub async fn with_files(repo: &Path, commit: &str, files: &[(String, String, String)]) -> Result<String> {
    let scratch = std::env::temp_dir().join(format!("mandalia-file-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
    let at = scratch.to_str().context("odd path")?;
    let mut entries = vec![];
    for (mode, file, text) in files {
        tokio::fs::write(&scratch, text).await?;
        entries.push(format!("{mode},{},{file}", must(repo, &["hash-object", "-w", "--no-filters", at]).await?));
    }
    let _ = tokio::fs::remove_file(&scratch).await;
    tree_with(repo, commit, &entries).await
}

/// The tree of `base`, a commit or `--empty`, with these entries added, each as "mode,object,path".
pub async fn tree_with(repo: &Path, base: &str, entries: &[String]) -> Result<String> {
    // A few at a time: a command line has a length.
    let adds: Vec<Vec<&str>> = entries.chunks(500).map(|c| ["update-index", "--add"].into_iter().chain(c.iter().flat_map(|e| ["--cacheinfo", e])).collect()).collect();
    let (read, write) = (["read-tree", base], ["write-tree"]);
    let steps: Vec<&[&str]> = [&read[..]].into_iter().chain(adds.iter().map(Vec::as_slice)).chain([&write[..]]).collect();
    with_index(repo, &steps).await
}

/// The output, or an error that says what git said.
pub async fn must(dir: &Path, args: &[&str]) -> Result<String> {
    let o = git(dir, args).await?;
    if !o.ok {
        bail!("git {}: {} {}", args.first().unwrap_or(&""), o.stderr.trim(), o.stdout.trim());
    }
    Ok(o.stdout.trim().to_owned())
}

pub async fn rev(dir: &Path, name: &str) -> Result<Option<String>> {
    let o = git(dir, &["rev-parse", "--verify", "-q", name]).await?;
    Ok(o.ok.then(|| o.stdout.trim().to_owned()))
}

pub async fn is_ancestor(dir: &Path, old: &str, new: &str) -> Result<bool> {
    Ok(git(dir, &["merge-base", "--is-ancestor", old, new]).await?.ok)
}

pub enum Merged {
    Commit(String),
    Conflict(String),
}

/// A merge commit of `theirs` into `ours`, made without a working copy. No ref moves.
pub async fn merge(repo: &Path, ours: &str, theirs: &str, message: &str) -> Result<Merged> {
    let o = git(repo, &["merge-tree", "--write-tree", "--name-only", ours, theirs]).await?;
    if !matches!(o.code, Some(0 | 1)) {
        bail!("git merge-tree: {}", o.stderr.trim());
    }
    let mut lines = o.stdout.lines();
    let tree = lines.next().context("git gave no tree")?.to_owned();
    if o.code == Some(1) {
        let files: Vec<&str> = lines.take_while(|l| !l.is_empty()).collect();
        return Ok(Merged::Conflict(files.join(", ")));
    }
    Ok(Merged::Commit(must(repo, &["commit-tree", &tree, "-p", ours, "-p", theirs, "-m", message]).await?))
}

/// Settings an agent may have changed are replaced before git looks at its folder.
pub async fn disarm(work: &Path) -> Result<()> {
    let config = "[core]\n\trepositoryformatversion = 0\n\tfilemode = true\n\tbare = false\n\tlogallrefupdates = true\n";
    tokio::fs::write(work.join(".git/config"), config).await.context("The working copy has no Git folder")?;
    let _ = tokio::fs::remove_file(work.join(".git/index.lock")).await;
    Ok(())
}
