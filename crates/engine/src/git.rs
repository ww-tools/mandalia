//! Git. The person's settings, hooks and helpers are never used.
use crate::run::{Out, run_with};
use anyhow::{Context, Result, bail};
use std::path::Path;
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
