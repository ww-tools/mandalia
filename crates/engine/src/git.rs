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

/// Git with a list of files of its own, so that nothing else is disturbed.
async fn with_index(repo: &Path, steps: &[&[&str]]) -> Result<String> {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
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

/// Puts the files of a plain folder into a repository, and gives the tree they are.
pub async fn add_tree(repo: &Path, folder: &Path) -> Result<String> {
    let work = format!("--work-tree={}", folder.to_str().context("odd path")?);
    with_index(repo, &[&[&work, "add", "-A", "-f"], &["write-tree"]]).await
}

/// `tree` with the folder `at` replaced by the tree `inside`.
pub async fn with_folder(repo: &Path, tree: &str, at: &str, inside: &str) -> Result<String> {
    let prefix = format!("--prefix={at}/");
    with_index(repo, &[&["read-tree", tree], &["--work-tree=.", "rm", "-r", "-f", "-q", "--cached", "--ignore-unmatch", "--", at], &["--work-tree=.", "read-tree", &prefix, inside], &["write-tree"]])
        .await
}

/// `commit`'s tree with these files, each with its mode and new text.
pub async fn with_files(repo: &Path, commit: &str, files: &[(String, String, String)]) -> Result<String> {
    let scratch = std::env::temp_dir().join(format!("mandalia-file-{}-{commit}", std::process::id()));
    let at = scratch.to_str().context("odd path")?;
    let mut entries = vec![];
    for (mode, file, text) in files {
        tokio::fs::write(&scratch, text).await?;
        entries.push(format!("{mode},{},{file}", must(repo, &["hash-object", "-w", "--no-filters", at]).await?));
    }
    let _ = tokio::fs::remove_file(&scratch).await;
    let mut add = vec!["update-index", "--add"];
    for e in &entries {
        add.extend(["--cacheinfo", e]);
    }
    with_index(repo, &[&["read-tree", commit], &add, &["write-tree"]]).await
}

/// The tree a plain folder would be in a repository.
pub async fn tree_of(folder: &Path) -> Result<String> {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!("mandalia-tree-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
    let _ = tokio::fs::remove_dir_all(&dir).await;
    tokio::fs::create_dir_all(&dir).await?;
    let tree = async {
        must(&dir, &["init", "-q", "--bare"]).await?;
        add_tree(&dir, folder).await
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

/// A merge commit of `theirs` into `ours`, made without a working copy. No ref moves. Each folder
/// in `taken` becomes the given tree, whatever the two sides did in it.
pub async fn merge(repo: &Path, ours: &str, theirs: &str, message: &str, taken: &[(String, String)]) -> Result<Merged> {
    let o = git(repo, &["merge-tree", "--write-tree", "--name-only", ours, theirs]).await?;
    if !matches!(o.code, Some(0 | 1)) {
        bail!("git merge-tree: {}", o.stderr.trim());
    }
    let mut lines = o.stdout.lines();
    let mut tree = lines.next().context("git gave no tree")?.to_owned();
    if o.code == Some(1) {
        let of_taken = |file: &str| taken.iter().any(|(at, _)| file.strip_prefix(at.as_str()).is_some_and(|rest| rest.starts_with('/')));
        let files: Vec<&str> = lines.take_while(|l| !l.is_empty()).filter(|f| !of_taken(f)).collect();
        if !files.is_empty() {
            return Ok(Merged::Conflict(files.join(", ")));
        }
    }
    for (at, inside) in taken {
        tree = with_folder(repo, &tree, at, inside).await?;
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
