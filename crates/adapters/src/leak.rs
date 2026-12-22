//! A credential handed to a step must not leave in its work. Before a workspace's commits go
//! anywhere they are fetched into a quarantine repository, and everything new in them (file
//! contents, file names, commit messages) is searched for the exact values (ADR 0011).

use crate::git::{self, refused, unavailable};
use crate::proc::{self, ProcError};
use crate::repos::{Repos, io_failed, path_text, remove_tree};
use domain::types::ProjectId;
use engine::AdapterError;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

/// A shorter value is not searched for: it would be found by chance.
const SHORTEST: usize = 8;
/// How much of a word must follow the known start of a secret for it to be taken as one.
const SHAPE_TAIL: usize = 32;
/// The most places that are named.
const MOST_LEAKS: usize = 10;

/// One value that must not leave, and the name a person knows it by.
pub struct Secret {
    pub value: String,
    pub name: String,
}

/// Everything that is searched for.
#[derive(Default)]
pub struct Sought {
    needles: Vec<(Vec<u8>, String)>,
    /// How a secret whose value is not known begins.
    shapes: Vec<Vec<u8>>,
    /// What to look for could not be read: nothing may leave.
    unread: bool,
}

/// Says what must not leave, asked each time: keys are replaced while the program runs.
pub type Secrets = Arc<dyn Fn() -> Sought + Send + Sync>;

/// A secret found in the work: where, and which one by name. Never the value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Leak {
    pub place: String,
    pub secret: String,
}

impl Leak {
    /// What a person is told.
    pub fn sentence(&self) -> String {
        format!(
            "This work was not kept because {} was found in {}; replace that key with a new one.",
            self.secret, self.place
        )
    }
}

impl Sought {
    pub fn new<'a>(
        secrets: impl IntoIterator<Item = Secret>,
        shapes: impl IntoIterator<Item = &'a str>,
    ) -> Sought {
        let mut needles = BTreeMap::new();
        for secret in secrets {
            let value = secret.value.trim();
            let lines = value.lines().map(str::trim);
            for part in std::iter::once(value).chain(lines) {
                if part.len() >= SHORTEST {
                    needles.insert(part.as_bytes().to_vec(), secret.name.clone());
                }
            }
        }
        Sought {
            needles: needles.into_iter().collect(),
            shapes: shapes
                .into_iter()
                .filter(|s| !s.is_empty())
                .map(|s| s.as_bytes().to_vec())
                .collect(),
            unread: false,
        }
    }

    /// What must not leave cannot be said just now: no work is taken until it can.
    pub fn unreadable() -> Sought {
        Sought {
            unread: true,
            ..Sought::default()
        }
    }

    /// True when there is nothing to search for.
    pub fn is_empty(&self) -> bool {
        !self.unread && self.needles.is_empty() && self.shapes.is_empty()
    }

    /// The longest piece that can be one secret.
    fn longest(&self) -> usize {
        let needle = self.needles.iter().map(|(n, _)| n.len()).max();
        let shape = self.shapes.iter().map(|s| s.len() + SHAPE_TAIL).max();
        needle.max(shape).unwrap_or(0)
    }

    /// The name of a secret that is in `bytes`.
    fn found(&self, bytes: &[u8]) -> Option<&str> {
        let holds = |needle: &[u8]| {
            bytes
                .windows(needle.len())
                .any(|w| w[0] == needle[0] && w == needle)
        };
        if let Some((_, name)) = self.needles.iter().find(|(n, _)| holds(n)) {
            return Some(name);
        }
        let word = |b: &u8| b.is_ascii_alphanumeric() || *b == b'_' || *b == b'-';
        let shaped = self.shapes.iter().any(|shape| {
            bytes.windows(shape.len() + SHAPE_TAIL).any(|w| {
                w[0] == shape[0] && w.starts_with(shape) && w[shape.len()..].iter().all(word)
            })
        });
        shaped.then_some("the sign-in key of an AI account")
    }

    /// `text` as it may be shown: a file name can itself hold a secret.
    fn shown(&self, text: &str) -> String {
        if self.found(text.as_bytes()).is_some() {
            return "(a name that holds the secret)".to_string();
        }
        let plain = |c: char| if c.is_control() { ' ' } else { c };
        text.chars().map(plain).take(200).collect()
    }
}

/// Searches a stream of any length, piece by piece, keeping only as much as one secret.
struct Search<'a> {
    sought: &'a Sought,
    tail: Vec<u8>,
    found: Option<&'a str>,
}

impl<'a> Search<'a> {
    fn new(sought: &'a Sought) -> Search<'a> {
        Search {
            sought,
            tail: Vec::new(),
            found: None,
        }
    }

    fn feed(&mut self, piece: &[u8]) {
        if self.found.is_some() {
            return;
        }
        self.tail.extend_from_slice(piece);
        self.found = self.sought.found(&self.tail);
        let keep = self.sought.longest().saturating_sub(1);
        self.tail.drain(..self.tail.len().saturating_sub(keep));
    }
}

/// Reads what `git cat-file --batch` prints and searches each object by itself.
struct Objects<'a> {
    sought: &'a Sought,
    header: Vec<u8>,
    /// The object being read: its id, its kind, the bytes still to come (its end of line
    /// among them) and the search.
    now: Option<(String, String, u64, Search<'a>)>,
    /// Id, kind and secret of each object that holds one.
    hits: Vec<(String, String, &'a str)>,
    /// How many objects were read to their end.
    read: usize,
    broken: bool,
}

impl<'a> Objects<'a> {
    fn new(sought: &'a Sought) -> Objects<'a> {
        Objects {
            sought,
            header: Vec::new(),
            now: None,
            hits: Vec::new(),
            read: 0,
            broken: false,
        }
    }

    fn feed(&mut self, mut piece: &[u8]) {
        while !piece.is_empty() && !self.broken {
            if let Some((id, kind, left, search)) = &mut self.now {
                let take = usize::try_from(*left).map_or(piece.len(), |l| l.min(piece.len()));
                let content = usize::try_from(*left - 1).map_or(take, |c| c.min(take));
                search.feed(&piece[..content]);
                *left -= take as u64;
                piece = &piece[take..];
                if *left == 0 {
                    if let Some(name) = search.found {
                        self.hits.push((id.clone(), kind.clone(), name));
                    }
                    self.now = None;
                    self.read += 1;
                }
                continue;
            }
            let Some(end) = piece.iter().position(|b| *b == b'\n') else {
                self.header.extend_from_slice(piece);
                self.broken = self.header.len() > 200;
                return;
            };
            self.header.extend_from_slice(&piece[..end]);
            piece = &piece[end + 1..];
            let line = String::from_utf8_lossy(&self.header).into_owned();
            self.header.clear();
            let mut words = line.split(' ');
            let (id, kind, size) = (words.next(), words.next(), words.next());
            match (id, kind, size.and_then(|s| s.parse::<u64>().ok())) {
                (Some(id), Some(kind), Some(size)) => {
                    let search = Search::new(self.sought);
                    self.now = Some((id.to_string(), kind.to_string(), size + 1, search));
                }
                // An object git does not have: nothing can be said about the work.
                _ => self.broken = true,
            }
        }
    }
}

/// A repository that holds what a hand-over would bring, and is removed when dropped.
pub(crate) struct Quarantine {
    dir: PathBuf,
}

impl Quarantine {
    pub(crate) fn dir(&self) -> &Path {
        &self.dir
    }
}

impl Drop for Quarantine {
    fn drop(&mut self) {
        let _ = remove_tree(&self.dir);
    }
}

pub(crate) enum Checked {
    Clean(Quarantine),
    Leaked(Vec<Leak>),
}

static NUMBER: AtomicU64 = AtomicU64::new(0);

/// Fetches `refs` of the repository `from` beside the project's and searches all that is new
/// in them. A clean quarantine is what the project's repository then fetches from, so that
/// what is taken is what was searched.
pub(crate) fn check(
    repos: &Repos,
    project: &ProjectId,
    from: &Path,
    refs: &[&str],
    sought: &Sought,
) -> Result<Checked, AdapterError> {
    if sought.unread {
        return Err(unavailable(
            "the keys to look for in the new work cannot be read",
        ));
    }
    let number = NUMBER.fetch_add(1, Ordering::Relaxed);
    let name = format!("{project}.{}.{number}", std::process::id());
    let quarantine = Quarantine {
        dir: repos.data_root().join("quarantine").join(name),
    };
    let dir = quarantine.dir();
    remove_tree(dir)?;
    fs::create_dir_all(dir).map_err(|e| io_failed("making the folder for the check", &e))?;
    let format = repos.on(project, &["rev-parse", "--show-object-format"])?;
    let format = format!("--object-format={format}");
    let at = path_text(dir)?;
    let init = ["init", "--quiet", "--bare", "--template=", &format, at];
    repos.git.bytes(&init, Vec::new())?;
    let theirs = repos.bare(project).join("objects");
    let line = format!("{}\n", path_text(&theirs)?);
    fs::write(dir.join("objects/info/alternates"), line)
        .map_err(|e| io_failed("writing the folder for the check", &e))?;
    let git_dir = format!("--git-dir={at}");
    let specs: Vec<String> = refs.iter().map(|r| format!("+{r}:{r}")).collect();
    let mut args = vec![
        git_dir.as_str(),
        "fetch",
        "--quiet",
        "--no-tags",
        "--no-write-fetch-head",
        git::UPLOAD_PACK,
        path_text(from)?,
    ];
    args.extend(specs.iter().map(String::as_str));
    repos.git.bytes(&args, Vec::new())?;
    let leaks = search(repos, project, &git_dir, refs, sought)?;
    Ok(if leaks.is_empty() {
        Checked::Clean(quarantine)
    } else {
        Checked::Leaked(leaks)
    })
}

/// Searches what `refs` hold that no ref of the project's repository holds.
fn search(
    repos: &Repos,
    project: &ProjectId,
    git_dir: &str,
    refs: &[&str],
    sought: &Sought,
) -> Result<Vec<Leak>, AdapterError> {
    let held = repos.on(
        project,
        &["for-each-ref", "--format=%(objectname) %(*objectname)"],
    )?;
    let mut range = String::new();
    for name in refs {
        range.push_str(name);
        range.push('\n');
    }
    for sha in held.split_whitespace().collect::<BTreeSet<_>>() {
        range.push_str(&format!("^{sha}\n"));
    }
    let list = [git_dir, "rev-list", "--objects", "--stdin"];
    let listed = repos.git.bytes(&list, range.clone().into_bytes())?;
    let listed = String::from_utf8_lossy(&listed);
    let mut ids = String::new();
    let mut paths = BTreeMap::new();
    for line in listed.lines() {
        let (id, path) = line.split_once(' ').unwrap_or((line, ""));
        ids.push_str(id);
        ids.push('\n');
        paths.insert(id, path);
    }
    let mut leaks: Vec<Leak> = Vec::new();
    let mut add = |place: String, secret: &str| {
        let leak = Leak {
            place,
            secret: secret.to_string(),
        };
        if leaks.len() < MOST_LEAKS && !leaks.contains(&leak) {
            leaks.push(leak);
        }
    };
    // Whole paths, which no single object holds: a value may hold a `/`.
    let log = [
        git_dir,
        "log",
        "--format=",
        "--name-only",
        "-z",
        "-m",
        "--root",
        "--no-renames",
        "--stdin",
    ];
    let names = repos.git.bytes(&log, range.into_bytes())?;
    for name in names.split(|b| *b == 0) {
        if let Some(secret) = sought.found(name) {
            let shown = sought.shown(&String::from_utf8_lossy(name));
            add(format!("the name of a file {shown}"), secret);
        }
    }
    let asked = paths.len();
    let mut objects = Objects::new(sought);
    let mut command = git::Git::command();
    command.args([git_dir, "cat-file", "--batch"]);
    let code = proc::stream(command, ids.into_bytes(), repos.git.limit(), |piece| {
        objects.feed(piece)
    })
    .map_err(|e| match e {
        ProcError::Start(why) => unavailable(format!("git could not be started: {why}")),
        ProcError::TimedOut => unavailable("git did not finish in time"),
        ProcError::TooMuch => refused("git answered with more than can be handled"),
    })?;
    // Every object asked for has to have been seen.
    if code != Some(0) || objects.broken || objects.read != asked {
        return Err(refused("the new work could not be searched"));
    }
    for (id, kind, secret) in objects.hits {
        let path = paths.get(id.as_str()).copied().unwrap_or("");
        let shown = sought.shown(path);
        add(
            match kind.as_str() {
                "blob" => format!("the file {shown}"),
                "tree" => "the name of a file".to_string(),
                _ => "the message of a saved change (a commit message)".to_string(),
            },
            secret,
        );
    }
    Ok(leaks)
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str = "canary-leak-key-0123456789";

    fn sought() -> Sought {
        let secret = |value: &str, name: &str| Secret {
            value: value.to_string(),
            name: name.to_string(),
        };
        Sought::new(
            [secret(KEY, "the key"), secret("short12", "tiny")],
            ["sk-x-"],
        )
    }

    #[test]
    fn l08_a_value_cut_over_two_reads_is_found_and_a_short_one_is_not_searched_for() {
        let sought = sought();
        for cut in 1..KEY.len() {
            let mut search = Search::new(&sought);
            search.feed(b"\x00\xff before ");
            search.feed(&KEY.as_bytes()[..cut]);
            search.feed(&KEY.as_bytes()[cut..]);
            assert_eq!(search.found, Some("the key"), "{cut}");
            assert!(search.tail.len() < KEY.len() + SHAPE_TAIL);
        }
        assert_eq!(sought.found(b"short12"), None);
        assert_eq!(sought.found(b"sk-x-short"), None);
        let token = format!("sk-x-{}", "a".repeat(SHAPE_TAIL));
        assert!(sought.found(token.as_bytes()).is_some());
    }

    #[test]
    fn the_objects_of_a_batch_are_searched_one_by_one_however_they_are_cut() {
        let sought = sought();
        let (head, tail) = KEY.split_at(10);
        let batch = format!(
            "a1 blob {}\n{head}\na2 blob {}\n{tail}\na3 commit {}\n{KEY}\n",
            head.len(),
            tail.len(),
            KEY.len()
        );
        for size in [1, 7, batch.len()] {
            let mut objects = Objects::new(&sought);
            batch.as_bytes().chunks(size).for_each(|p| objects.feed(p));
            let hits: Vec<_> = objects.hits.iter().map(|h| h.0.as_str()).collect();
            assert_eq!(hits, ["a3"], "{size}");
            assert!(!objects.broken && objects.now.is_none());
        }
    }
}
