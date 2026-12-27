//! Git. The person's settings, hooks and helpers are never used.
use crate::run::{Out, run_with};
use anyhow::{Context, Result, bail};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

/// Our own settings, in a file because git drops the ones on its command line for the half of a
/// fetch that reads another repository.
const SETTINGS: &str = "/tmp/mandalia.gitconfig";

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

/// The tree a plain folder would be in a repository.
pub async fn tree_of(folder: &Path) -> Result<String> {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!("mandalia-tree-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
    let _ = tokio::fs::remove_dir_all(&dir).await;
    tokio::fs::create_dir_all(&dir).await?;
    let work = format!("--work-tree={}", folder.to_str().context("odd path")?);
    let tree = async {
        must(&dir, &["init", "-q", "--bare"]).await?;
        must(&dir, &["--git-dir=.", &work, "add", "-A", "-f"]).await?;
        must(&dir, &["--git-dir=.", "write-tree"]).await
    }
    .await;
    let _ = tokio::fs::remove_dir_all(&dir).await;
    tree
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
    match o.code {
        Some(0) => {
            let tree = o.stdout.lines().next().context("git gave no tree")?;
            Ok(Merged::Commit(must(repo, &["commit-tree", tree, "-p", ours, "-p", theirs, "-m", message]).await?))
        }
        Some(1) => Ok(Merged::Conflict(o.stdout.lines().skip(1).take_while(|l| !l.is_empty()).collect::<Vec<_>>().join(", "))),
        _ => bail!("git merge-tree: {}", o.stderr.trim()),
    }
}

/// Settings an agent may have changed are replaced before git looks at its folder.
pub async fn disarm(work: &Path) -> Result<()> {
    let config = "[core]\n\trepositoryformatversion = 0\n\tfilemode = true\n\tbare = false\n\tlogallrefupdates = true\n";
    tokio::fs::write(work.join(".git/config"), config).await.context("The working copy has no Git folder")?;
    let _ = tokio::fs::remove_file(work.join(".git/index.lock")).await;
    Ok(())
}
