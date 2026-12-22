//! The `git` program, run with a fixed environment: no settings of the computer or the
//! person, no credential helper, no hooks, no prompts, and a time limit. Every error is the
//! engine's [`AdapterError`], and none carries an address with a password in it.

use crate::proc::{self, Finished, ProcError};
use domain::names::PRODUCT;
use domain::types::{CommitSha, PatchId, TreeHash};
use engine::AdapterError;
use std::process::Command;
use std::time::Duration;

const OUTPUT_CAP: usize = 256 * 1024 * 1024;

/// Settings passed on the command line, so that no file can change them.
const SETTINGS: &[&str] = &[
    "core.hooksPath=/dev/null",
    "core.fsmonitor=false",
    "credential.helper=",
    // Workspaces belong to the unprivileged user of the step, not to the kernel.
    "safe.directory=*",
    "protocol.allow=never",
    "protocol.file.allow=always",
    "protocol.https.allow=always",
    "fetch.fsckObjects=true",
    "gc.auto=0",
];

/// How git reads another repository: it clears the settings of the command line for that
/// half, so what a folder owned by another user needs is said again.
pub(crate) const UPLOAD_PACK: &str = "--upload-pack=git -c safe.directory='*' upload-pack";

#[derive(Clone, Debug)]
pub(crate) struct Git {
    limit: Duration,
}

pub(crate) fn refused(message: impl Into<String>) -> AdapterError {
    AdapterError::Refused(message.into())
}

pub(crate) fn unavailable(message: impl Into<String>) -> AdapterError {
    AdapterError::Unavailable(message.into())
}

/// Takes `user:password@` out of every address in a message, and keeps it short.
pub(crate) fn scrub(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find("://") {
        let (before, after) = rest.split_at(at + 3);
        out.push_str(before);
        let end = after
            .find(|c: char| c == '/' || c.is_whitespace() || c == '\'' || c == '"')
            .unwrap_or(after.len());
        let host = &after[..end];
        out.push_str(host.rsplit_once('@').map_or(host, |(_, h)| h));
        rest = &after[end..];
    }
    out.push_str(rest);
    out.trim().chars().take(300).collect()
}

impl Git {
    pub fn new(limit: Duration) -> Git {
        Git { limit }
    }

    pub fn limit(&self) -> Duration {
        self.limit
    }

    /// The command with the fixed environment and settings, ready for more arguments.
    pub fn command() -> Command {
        let mut command = Command::new("git");
        command.env_clear();
        for keep in ["PATH", "SYSTEMROOT", "TEMP", "TMPDIR"] {
            if let Some(value) = std::env::var_os(keep) {
                command.env(keep, value);
            }
        }
        let author = PRODUCT;
        let mail = format!("{PRODUCT}@localhost");
        command.envs([
            ("HOME", "/nonexistent"),
            ("LC_ALL", "C"),
            ("GIT_CONFIG_NOSYSTEM", "1"),
            ("GIT_CONFIG_GLOBAL", "/dev/null"),
            ("GIT_TERMINAL_PROMPT", "0"),
            ("GIT_NO_LAZY_FETCH", "1"),
            ("GIT_NO_REPLACE_OBJECTS", "1"),
        ]);
        command.env("GIT_AUTHOR_NAME", author);
        command.env("GIT_COMMITTER_NAME", author);
        command.env("GIT_AUTHOR_EMAIL", &mail);
        command.env("GIT_COMMITTER_EMAIL", &mail);
        for setting in SETTINGS {
            command.args(["-c", setting]);
        }
        command
    }

    /// Runs git and hands back how it ended, whatever the exit code.
    pub fn any(&self, args: &[&str], input: Vec<u8>) -> Result<Finished, AdapterError> {
        let mut command = Git::command();
        command.args(args);
        proc::run(command, input, self.limit, OUTPUT_CAP).map_err(|e| match e {
            ProcError::Start(why) => unavailable(format!("git could not be started: {why}")),
            ProcError::TimedOut => unavailable("git did not finish in time"),
            ProcError::TooMuch => refused("git answered with more than can be handled"),
        })
    }

    /// [`Git::text`] for a command that writes a commit: it is dated `seconds`, so that the
    /// same parts always give the same commit.
    pub(crate) fn text_dated(&self, args: &[&str], seconds: u64) -> Result<String, AdapterError> {
        let mut command = Git::command();
        let when = format!("@{seconds} +0000");
        command.env("GIT_AUTHOR_DATE", &when);
        command.env("GIT_COMMITTER_DATE", &when);
        command.args(args);
        let done = proc::run(command, Vec::new(), self.limit, OUTPUT_CAP)
            .map_err(|_| unavailable("git could not be run"))?;
        match done.code {
            Some(0) => Ok(String::from_utf8_lossy(&done.stdout).trim().to_string()),
            Some(_) | None => Err(failed(&done)),
        }
    }

    /// Runs git, expecting success, and returns what it printed.
    pub fn bytes(&self, args: &[&str], input: Vec<u8>) -> Result<Vec<u8>, AdapterError> {
        let done = self.any(args, input)?;
        match done.code {
            Some(0) => Ok(done.stdout),
            Some(_) => Err(failed(&done)),
            None => Err(unavailable("git was stopped before it finished")),
        }
    }

    /// [`Git::bytes`] as trimmed text.
    pub fn text(&self, args: &[&str]) -> Result<String, AdapterError> {
        let out = self.bytes(args, Vec::new())?;
        Ok(String::from_utf8_lossy(&out).trim().to_string())
    }
}

pub(crate) fn failed(done: &Finished) -> AdapterError {
    let said = scrub(&String::from_utf8_lossy(&done.stderr));
    refused(format!(
        "the saved code could not be worked with (git said: {said})"
    ))
}

fn unreadable(what: &str) -> AdapterError {
    refused(format!(
        "git gave an answer that could not be read ({what})"
    ))
}

pub(crate) fn parse_commit(text: &str) -> Result<CommitSha, AdapterError> {
    CommitSha::parse(text.trim()).map_err(|_| unreadable("a commit id"))
}

pub(crate) fn parse_tree(text: &str) -> Result<TreeHash, AdapterError> {
    TreeHash::parse(text.trim()).map_err(|_| unreadable("a tree id"))
}

/// `git patch-id` prints `<patch id> <commit>`; an empty change prints nothing.
pub(crate) fn parse_patch_id(out: &[u8]) -> Result<PatchId, AdapterError> {
    let text = String::from_utf8_lossy(out);
    let first = text.split_whitespace().next();
    let id = first.map_or_else(|| "0".repeat(40), str::to_string);
    PatchId::parse(&id).map_err(|_| unreadable("a patch id"))
}

/// The commits named by the lines of
/// `for-each-ref --format=%(objecttype) %(objectname) %(*objecttype) %(*objectname)`:
/// what a ref points at, or what its tag points at. No ref name is read, so none an agent
/// chose is ever handed back to git.
pub(crate) fn parse_tips(out: &[u8]) -> Vec<CommitSha> {
    String::from_utf8_lossy(out)
        .lines()
        .flat_map(|line| {
            let words: Vec<&str> = line.split_whitespace().collect();
            words
                .as_chunks::<2>()
                .0
                .iter()
                .filter(|pair| pair[0] == "commit")
                .filter_map(|pair| CommitSha::parse(pair[1]).ok())
                .collect::<Vec<_>>()
        })
        .collect()
}

/// A branch or ref name that cannot be read as an option, a path out, or a refspec.
pub(crate) fn safe_ref(name: &str) -> bool {
    let plain = |c: char| c.is_ascii_alphanumeric() || "._-/".contains(c);
    !name.is_empty()
        && name.len() <= 200
        && name.chars().all(plain)
        && !name.contains("..")
        && name.split('/').all(|part| {
            !part.is_empty() && !part.starts_with(['-', '.']) && !part.ends_with(".lock")
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn names_that_could_escape_are_refused() {
        for bad in [
            "", "-x", "a/-x", "../x", "a..b", "/a", "a/", "a//b", "a b", "a:b", "+a", "a\\b",
            "a@{1}", "a/.git", "x.lock",
        ] {
            assert!(!safe_ref(bad), "{bad}");
        }
        assert!(safe_ref("t/APP-12") && safe_ref("refs/heads/main"));
    }

    #[test]
    fn a_password_in_an_address_never_reaches_a_message() {
        let said = scrub("fatal: unable to access 'https://me:canary-secret@host.test/x.git/'");
        assert!(!said.contains("canary-secret"), "{said}");
        assert!(said.contains("https://host.test/x.git"), "{said}");
    }

    proptest! {
        #[test]
        fn fuzz_git_output(bytes in proptest::collection::vec(any::<u8>(), 0..400)) {
            let text = String::from_utf8_lossy(&bytes).into_owned();
            let _ = parse_commit(&text);
            let _ = parse_tree(&text);
            let _ = parse_patch_id(&bytes);
            for sha in parse_tips(&bytes) {
                prop_assert!(sha.as_str().len() >= 40);
            }
            prop_assert!(scrub(&text).chars().count() <= 300);
        }

        #[test]
        fn fuzz_tip_lines(sha in "[0-9a-f]{40}", rest in "\\PC{0,60}") {
            let tips = parse_tips(format!("commit {sha} {rest}").as_bytes());
            prop_assert_eq!(tips.first().map(CommitSha::as_str), Some(sha.as_str()));
        }
    }
}
