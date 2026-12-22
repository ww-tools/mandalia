//! What one request changed, for a person to read. It is bounded in every direction, and what
//! was left out is said.

use crate::git;
use crate::repos::{EMPTY_TREE, Repos, ticket_branch};
use domain::types::{CommitSha, ProjectId, TicketId};
use engine::AdapterError;

/// The most files shown.
const FILES: usize = 200;
/// The most bytes of one file's patch.
const PATCH: usize = 64 * 1024;
/// The most bytes of all patches together.
const TOTAL: usize = 1024 * 1024;
/// A file with more changed lines than this is named but not shown.
const LINES: u64 = 20_000;
/// Stands where a part of a patch is not shown.
const CUT: &str = "(the rest of this file's change is not shown)\n";

/// One file of a change.
#[derive(Debug)]
pub struct FileChange {
    pub path: String,
    pub added: u64,
    pub removed: u64,
    /// The unified diff of this file, cleaned.
    pub patch: String,
    /// True when the patch is not the whole of it.
    pub cut: bool,
}

/// What a request changed.
#[derive(Debug, Default)]
pub struct TicketChange {
    /// The commit it was published as, or `None` while it is a branch.
    pub commit: Option<CommitSha>,
    pub files: Vec<FileChange>,
    /// The changed files that are not in `files`.
    pub left_out: u64,
}

/// The sections of the first file of a patch. A path that was a file and became a folder also
/// matches what is now inside it, and that belongs to the other paths.
fn own_sections(mut patch: Vec<u8>) -> Vec<u8> {
    let mut lines = patch.split_inclusive(|b| *b == b'\n');
    let first = lines.next().unwrap_or_default();
    let mut end = first.len();
    for line in lines {
        if line.starts_with(b"diff --git ") && line != first {
            break;
        }
        end += line.len();
    }
    patch.truncate(end);
    patch
}

fn within(mut text: String, limit: usize) -> (String, bool) {
    if text.len() <= limit {
        return (text, false);
    }
    let mut end = limit;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    let end = text[..end].rfind('\n').map_or(0, |at| at + 1);
    text.truncate(end);
    (text, true)
}

impl Repos {
    /// The change of a published request (`merged`), or else of its branch since it left
    /// `main`. `clean` sees each whole patch and path before anything is cut off.
    pub fn ticket_change(
        &self,
        project: &ProjectId,
        ticket: &TicketId,
        merged: Option<&CommitSha>,
        clean: &dyn Fn(&[u8]) -> Vec<u8>,
    ) -> Result<TicketChange, AdapterError> {
        let mut shown = TicketChange {
            commit: merged.cloned(),
            ..TicketChange::default()
        };
        if !self.bare(project).join("HEAD").is_file() {
            return Ok(shown);
        }
        let Some((from, to)) = self.ends(project, ticket, merged)? else {
            return Ok(shown);
        };
        let dir = self.git_dir(project)?;
        // A file past this size counts as not text, so its patch is never made.
        let diff = |how: &str, path: Option<&str>| {
            let mut args = vec!["-c", "core.bigFileThreshold=1m", &dir];
            args.extend(["--literal-pathspecs", "diff-tree", "-r", "--no-renames"]);
            args.extend(["--no-ext-diff", "--no-textconv", how]);
            if how == "--numstat" {
                args.push("-z");
            }
            args.extend([from.as_str(), to.as_str()]);
            if let Some(path) = path {
                args.extend(["--", path]);
            }
            self.git.bytes(&args, Vec::new())
        };
        let listed = diff("--numstat", None)?;
        let text = |bytes: &[u8]| String::from_utf8_lossy(&clean(bytes)).into_owned();
        let mut room = TOTAL;
        for entry in listed.split(|b| *b == 0).filter(|e| !e.is_empty()) {
            if shown.files.len() == FILES {
                shown.left_out += 1;
                continue;
            }
            let mut parts = entry.splitn(3, |b| *b == b'\t');
            let mut count = || {
                let part = parts.next().unwrap_or_default();
                String::from_utf8_lossy(part).parse::<u64>().ok()
            };
            let (added, removed) = (count(), count());
            let path = parts.next().unwrap_or_default();
            let lines = added.zip(removed).map(|(a, r)| a.saturating_add(r));
            let (patch, mut cut) = match (lines, std::str::from_utf8(path)) {
                (Some(n), Ok(name)) if n <= LINES && room > 0 => {
                    let own = own_sections(diff("-p", Some(name))?);
                    within(text(&own), PATCH.min(room))
                }
                // Not text, too long, or no room left.
                (Some(_) | None, Ok(_) | Err(_)) => (String::new(), true),
            };
            room -= patch.len();
            let mut patch = patch;
            if cut {
                patch.push_str(CUT);
            }
            // A binary file has no lines to count.
            cut |= lines.is_none();
            shown.files.push(FileChange {
                path: text(path),
                added: added.unwrap_or(0),
                removed: removed.unwrap_or(0),
                patch,
                cut,
            });
        }
        Ok(shown)
    }

    /// The two commits the change lies between; none when there is nothing to show yet.
    fn ends(
        &self,
        project: &ProjectId,
        ticket: &TicketId,
        merged: Option<&CommitSha>,
    ) -> Result<Option<(String, String)>, AdapterError> {
        let empty = EMPTY_TREE.to_string();
        if let Some(merged) = merged {
            let before = self.resolve(project, &format!("{merged}^1"))?;
            let from = before.map_or(empty, |c| c.to_string());
            return Ok(Some((from, merged.to_string())));
        }
        let branch = format!("refs/heads/{}", ticket_branch(ticket));
        let Some(head) = self.resolve(project, &branch)? else {
            return Ok(None);
        };
        let main = self.main_ref(project)?;
        let dir = self.git_dir(project)?;
        let done = self
            .git
            .any(&[&dir, "merge-base", &main, head.as_str()], Vec::new())?;
        let from = match done.code {
            Some(0) => git::parse_commit(&String::from_utf8_lossy(&done.stdout))?.to_string(),
            Some(1) => empty,
            Some(_) | None => return Err(git::failed(&done)),
        };
        Ok(Some((from, head.to_string())))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{Temp, commit, imported, project, run_in};

    fn same(bytes: &[u8]) -> Vec<u8> {
        bytes.to_vec()
    }

    #[test]
    fn a_change_is_bounded_and_says_what_it_leaves_out() {
        let temp = Temp::new();
        let repos = imported(&temp);
        let from = temp.path().join("source");
        let bare = repos.bare(&project()).display().to_string();
        let ticket = TicketId::parse("APP-1").unwrap();
        let none = repos
            .ticket_change(&project(), &ticket, None, &same)
            .unwrap();
        assert!(none.files.is_empty() && none.commit.is_none());

        let long = "word word word\n".repeat(10_000);
        let tip = commit(&from, "long.txt", &long);
        for n in 0..FILES {
            std::fs::write(from.join(format!("many-{n:03}.txt")), "x\n").unwrap();
        }
        let tip2 = commit(&from, ":(top)*.txt", "not a pattern\n");
        assert_ne!(tip, tip2);
        run_in(&from, &["push", "-q", &bare, "main"]);
        let got = repos
            .ticket_change(&project(), &ticket, Some(&tip), &same)
            .unwrap();
        assert_eq!(got.files.len(), 1);
        let file = &got.files[0];
        assert_eq!((file.path.as_str(), file.added), ("long.txt", 10_000));
        assert!(file.cut && file.patch.len() <= PATCH + CUT.len() && file.patch.ends_with(CUT));

        let got = repos
            .ticket_change(&project(), &ticket, Some(&tip2), &same)
            .unwrap();
        assert_eq!(got.files.len(), FILES);
        assert_eq!(got.left_out, 1);
        let odd = got.files.iter().find(|f| f.path == ":(top)*.txt").unwrap();
        assert!(odd.patch.contains("+not a pattern") && !odd.patch.contains("many-"));
    }

    #[test]
    fn a_change_keeps_its_limits_and_gives_each_path_only_its_own_patch() {
        let temp = Temp::new();
        let repos = imported(&temp);
        let from = temp.path().join("source");
        let bare = repos.bare(&project()).display().to_string();
        let ticket = TicketId::parse("APP-1").unwrap();
        let change = |tip: &CommitSha| {
            run_in(&from, &["push", "-q", &bare, "main"]);
            repos
                .ticket_change(&project(), &ticket, Some(tip), &same)
                .unwrap()
        };

        commit(&from, "a", "was a file\n");
        std::fs::remove_file(from.join("a")).unwrap();
        std::fs::create_dir(from.join("a")).unwrap();
        let got = change(&commit(&from, "a/b", "now inside a folder\n"));
        let paths: Vec<&str> = got.files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(paths, ["a", "a/b"]);
        let first = &got.files[0].patch;
        assert!(first.contains("-was a file"), "{first}");
        assert!(!first.contains("now inside"), "{first}");

        let huge = "0123456789abcde\n".repeat(70_000);
        let huge = change(&commit(&from, "huge.txt", &huge));
        let tall = change(&commit(&from, "tall.txt", &"x\n".repeat(20_001)));
        for file in [&huge.files[0], &tall.files[0]] {
            assert!(file.cut && file.patch == CUT, "{}", file.path);
        }

        for n in 0..30 {
            let text = "word word word\n".repeat(4_000);
            std::fs::write(from.join(format!("wide-{n:02}.txt")), text).unwrap();
        }
        let got = change(&commit(&from, "last.txt", "x\n"));
        let total: usize = got.files.iter().map(|f| f.patch.len()).sum();
        assert_eq!(got.files.len(), 31);
        assert!(total <= TOTAL + got.files.len() * CUT.len(), "{total}");
        assert!(got.files.iter().filter(|f| f.cut).count() >= 10);
    }
}
