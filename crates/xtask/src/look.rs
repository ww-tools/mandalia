//! Every read a check makes of the tree goes through here, so that "could not
//! look" is never mistaken for "nothing there". A read that fails for a passing
//! reason (a folder shared into a container answers "Cannot allocate memory" now
//! and then) is tried again, and every other failure names the path and the
//! error. Only the `_if_there` functions accept "not found", and only that.

use std::ffi::OsStr;
use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::time::Duration;

const TRIES: u32 = 5;

/// One thing in a folder, links followed.
pub(crate) struct Entry {
    pub name: String,
    pub path: PathBuf,
    pub is_dir: bool,
}

/// `read`, again after a short wait when it failed for a passing reason.
pub(crate) fn retried<T>(mut read: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    let mut tried = 1;
    loop {
        match read() {
            Err(e) if tried < TRIES && passing(e.kind()) => {
                std::thread::sleep(Duration::from_millis(u64::from(tried) * 50));
                tried += 1;
            }
            done => return done,
        }
    }
}

fn passing(kind: ErrorKind) -> bool {
    matches!(
        kind,
        ErrorKind::OutOfMemory | ErrorKind::Interrupted | ErrorKind::WouldBlock
    )
}

fn unread(path: &Path, error: &io::Error) -> Vec<String> {
    vec![format!("{}: {error}", path.display())]
}

/// `None` when nothing is at the path; any other failure stays one.
fn if_there<T>(path: &Path, read: io::Result<T>) -> Result<Option<T>, Vec<String>> {
    match read {
        Ok(value) => Ok(Some(value)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(unread(path, &e)),
    }
}

pub(crate) fn text(path: &Path) -> Result<String, Vec<String>> {
    retried(|| fs::read_to_string(path)).map_err(|e| unread(path, &e))
}

/// The text of a file that is allowed to be missing.
pub(crate) fn text_if_there(path: &Path) -> Result<Option<String>, Vec<String>> {
    if_there(path, retried(|| fs::read_to_string(path)))
}

/// Whether a file is at the path; an error when that cannot be told.
pub(crate) fn is_file(path: &Path) -> Result<bool, Vec<String>> {
    Ok(if_there(path, retried(|| fs::metadata(path)))?.is_some_and(|m| m.is_file()))
}

fn listed(dir: &Path) -> io::Result<Vec<(String, PathBuf, fs::FileType)>> {
    fs::read_dir(dir)?
        .map(|entry| {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            Ok((name, entry.path(), entry.file_type()?))
        })
        .collect()
}

fn entries(listed: Vec<(String, PathBuf, fs::FileType)>) -> Result<Vec<Entry>, Vec<String>> {
    let mut found = Vec::new();
    for (name, path, kind) in listed {
        // A link that leads nowhere is something that could not be looked at.
        let is_dir = if kind.is_symlink() {
            retried(|| fs::metadata(&path))
                .map_err(|e| unread(&path, &e))?
                .is_dir()
        } else {
            kind.is_dir()
        };
        found.push(Entry { name, path, is_dir });
    }
    found.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(found)
}

/// What a folder holds, in a fixed order.
pub(crate) fn folder(dir: &Path) -> Result<Vec<Entry>, Vec<String>> {
    entries(retried(|| listed(dir)).map_err(|e| unread(dir, &e))?)
}

/// What a folder that is allowed to be missing holds.
pub(crate) fn folder_if_there(dir: &Path) -> Result<Vec<Entry>, Vec<String>> {
    entries(if_there(dir, retried(|| listed(dir)))?.unwrap_or_default())
}

/// Every file below a folder, in a fixed order; `enter` says which folders to read.
pub(crate) fn files_below(
    dir: &Path,
    enter: &dyn Fn(&Entry) -> bool,
) -> Result<Vec<PathBuf>, Vec<String>> {
    let mut found = Vec::new();
    let mut open = vec![dir.to_path_buf()];
    while let Some(next) = open.pop() {
        for entry in folder(&next)? {
            if !entry.is_dir {
                found.push(entry.path);
            } else if enter(&entry) {
                open.push(entry.path);
            }
        }
    }
    found.sort();
    Ok(found)
}

/// A check that found nothing to look at has not checked anything: the wrong or
/// an empty folder.
pub(crate) fn not_empty<T>(found: Vec<T>, dir: &Path, what: &str) -> Result<Vec<T>, Vec<String>> {
    if found.is_empty() {
        return Err(vec![format!(
            "{}: no {what} found, so nothing was checked",
            dir.display()
        )]);
    }
    Ok(found)
}

/// Whether the path ends in `.ending`.
pub(crate) fn ends_in(path: &Path, ending: &str) -> bool {
    path.extension() == Some(OsStr::new(ending))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A scratch folder that is removed when the test ends.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Scratch {
            let dir = std::env::temp_dir().join(format!("look-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Scratch(dir)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn failing(kind: ErrorKind, times: u32) -> (io::Result<u32>, u32) {
        let mut asked = 0;
        let got = retried(|| {
            asked += 1;
            if asked <= times {
                Err(io::Error::from(kind))
            } else {
                Ok(asked)
            }
        });
        (got, asked)
    }

    #[test]
    fn a_passing_failure_is_tried_again_until_it_works() {
        for kind in [
            ErrorKind::OutOfMemory,
            ErrorKind::Interrupted,
            ErrorKind::WouldBlock,
        ] {
            let (got, asked) = failing(kind, 2);
            assert_eq!((got.unwrap(), asked), (3, 3));
        }
    }

    #[test]
    fn a_failure_that_stays_is_given_back_after_a_few_tries() {
        let (got, asked) = failing(ErrorKind::OutOfMemory, u32::MAX);
        assert_eq!(got.unwrap_err().kind(), ErrorKind::OutOfMemory);
        assert_eq!(asked, TRIES);
        let (got, asked) = failing(ErrorKind::PermissionDenied, u32::MAX);
        assert_eq!(got.unwrap_err().kind(), ErrorKind::PermissionDenied);
        assert_eq!(asked, 1);
    }

    #[test]
    fn what_cannot_be_read_fails_and_names_the_path() {
        let scratch = Scratch::new("unread");
        let file = scratch.0.join("plain");
        fs::write(&file, "x").unwrap();
        // A file where a folder is expected, and a folder where a file is.
        for found in [
            folder(&file).err(),
            folder_if_there(&file).err(),
            files_below(&file, &|_| true).err(),
            text(&scratch.0).err(),
            text_if_there(&scratch.0).err(),
            text_if_there(&file.join("below")).err(),
            is_file(&file.join("below")).err(),
        ] {
            let said = found.unwrap().join("");
            assert!(said.contains("look-unread"), "{said}");
            assert!(said.contains("os error"), "{said}");
        }
    }

    #[test]
    fn only_not_found_counts_as_absent_and_only_where_it_is_said() {
        let scratch = Scratch::new("absent");
        let gone = scratch.0.join("gone");
        assert_eq!(text_if_there(&gone), Ok(None));
        assert_eq!(is_file(&gone), Ok(false));
        assert!(folder_if_there(&gone).unwrap().is_empty());
        assert!(text(&gone).is_err());
        assert!(folder(&gone).is_err());
        assert!(files_below(&gone, &|_| true).is_err());
        let none = not_empty(Vec::<u8>::new(), &scratch.0, "crate").unwrap_err();
        assert!(none[0].ends_with("no crate found, so nothing was checked"));
    }

    #[cfg(unix)]
    #[test]
    fn a_link_that_leads_nowhere_fails() {
        let scratch = Scratch::new("dangling");
        let link = scratch.0.join("link.rs");
        std::os::unix::fs::symlink(scratch.0.join("gone"), &link).unwrap();
        let said = folder(&scratch.0).err().unwrap().join("");
        assert!(said.contains("link.rs"), "{said}");
    }
}
