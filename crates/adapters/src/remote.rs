//! The worker's side of git over HTTP (ADR 0014): a worker of its own keeps a copy of the
//! main branch and of the branches of the requests it works on, in its own data folder, and
//! sends a request's branch back. Its sign-in reaches git through the environment of that one
//! run of git, so it is in no argument, address, settings file or message.

use crate::git::{Git, refused, safe_ref, unavailable};
use crate::proc::{self, ProcError};
use crate::repos::{Repos, io_failed, path_text, remove_tree, ticket_branch};
use domain::types::{ProjectId, TicketId};
use engine::AdapterError;
use std::fs;
use std::sync::{Mutex, PoisonError};

const OUTPUT_CAP: usize = 16 * 1024 * 1024;

const TOO_LARGE_TO_FETCH: &str = "The project is larger than a separate worker can fetch (the \
     limit is 256 MB). Use the worker built into the program for this project.";
const TOO_LARGE_TO_SEND: &str = "The change is larger than a separate worker can send (the \
     limit is 64 MB). Use the worker built into the program for this project.";

/// The kernel's saved code, reached from another computer.
pub struct Remote {
    repos: Repos,
    base: String,
    token: String,
    /// One fetch at a time: two would fight over the main branch of a copy.
    fetching: Mutex<()>,
}

/// What the kernel says it holds: the name of its main branch and every ref.
struct Held {
    main: String,
    names: Vec<String>,
}

fn parse_held(out: &[u8]) -> Held {
    let mut held = Held {
        main: "refs/heads/main".to_string(),
        names: Vec::new(),
    };
    for line in String::from_utf8_lossy(out).lines() {
        let Some((left, name)) = line.split_once('\t') else {
            continue;
        };
        match left.strip_prefix("ref: ") {
            Some(main) if name == "HEAD" && safe_ref(main) && main.starts_with("refs/heads/") => {
                held.main = main.to_string();
            }
            Some(_) => {}
            None => held.names.push(name.to_string()),
        }
    }
    held
}

impl Remote {
    /// `repos` are the worker's own; `base` is the address under which the kernel serves
    /// git, `token` the worker's own sign-in.
    pub fn new(repos: Repos, base: &str, token: &str) -> Remote {
        Remote {
            repos,
            base: base.trim_end_matches('/').to_string(),
            token: token.to_string(),
            fetching: Mutex::new(()),
        }
    }

    fn url(&self, project: &ProjectId) -> String {
        format!("{}/{project}.git", self.base)
    }

    /// Runs git with the worker's sign-in; `too_large` is what a refusal for size means.
    fn git(&self, args: &[&str], too_large: &str) -> Result<Vec<u8>, AdapterError> {
        let mut command = Git::command();
        for setting in [
            "protocol.http.allow=always",
            // A redirect would take the sign-in elsewhere.
            "http.followRedirects=false",
            // Or every push would send the whole history: the kernel shows a pusher no main.
            "push.negotiate=true",
        ] {
            command.args(["-c", setting]);
        }
        command
            .env("GIT_CONFIG_COUNT", "1")
            .env(
                "GIT_CONFIG_KEY_0",
                format!("http.{}/.extraHeader", self.base),
            )
            .env(
                "GIT_CONFIG_VALUE_0",
                format!("Authorization: Bearer {}", self.token),
            );
        command.args(args);
        let done = proc::run(command, Vec::new(), self.repos.git.limit(), OUTPUT_CAP).map_err(
            |e| match e {
                ProcError::Start(why) => unavailable(format!("git could not be started: {why}")),
                ProcError::TimedOut => unavailable("the code did not arrive in time"),
                ProcError::TooMuch => refused("git answered with more than can be handled"),
            },
        )?;
        if done.code == Some(0) {
            return Ok(done.stdout);
        }
        let said = String::from_utf8_lossy(&done.stderr).replace(&self.token, "[removed]");
        // git's own words for the status of the answer.
        let status = |code: &str| {
            said.contains(&format!("error: {code}")) || said.contains(&format!("HTTP {code}"))
        };
        // For these two git does not give the number: it wants to ask a person who the
        // worker is (401), or says the project is not there (404).
        let not_known =
            said.contains("could not read Username") || said.contains("Authentication failed");
        let not_there = said.contains("fatal: repository '") && said.contains("' not found");
        if status("413") {
            return Err(refused(too_large));
        }
        let why = format!(
            "the saved code could not be moved between this worker and the program (git said: {})",
            crate::git::scrub(&said)
        );
        // A no stays a no; anything else may work a moment later.
        if not_known || not_there || status("401") || status("403") || status("404") {
            Err(refused(why))
        } else {
            Err(unavailable(why))
        }
    }

    /// Makes the empty copy of a project, whole or not at all.
    fn start_copy(&self, project: &ProjectId) -> Result<(), AdapterError> {
        let bare = self.repos.bare(project);
        if bare.join("HEAD").is_file() {
            return Ok(());
        }
        let parent = self.repos.data_root().join("repos");
        fs::create_dir_all(&parent).map_err(|e| io_failed("making the folder for code", &e))?;
        let incoming = parent.join(format!(".incoming-{project}"));
        remove_tree(&incoming)?;
        remove_tree(&bare)?;
        let args = [
            "init",
            "--quiet",
            "--bare",
            "--template=",
            "--initial-branch=main",
            path_text(&incoming)?,
        ];
        self.repos.git.bytes(&args, Vec::new())?;
        fs::rename(&incoming, &bare).map_err(|e| io_failed("keeping the copy of the code", &e))
    }

    /// Brings the worker's copy to what the kernel holds now of the main branch and, with a
    /// request, of that request's branch.
    pub fn sync(&self, project: &ProjectId, ticket: Option<&TicketId>) -> Result<(), AdapterError> {
        let _one = self.fetching.lock().unwrap_or_else(PoisonError::into_inner);
        self.start_copy(project)?;
        let url = self.url(project);
        let listed = self.git(&["ls-remote", "--symref", "--", &url], TOO_LARGE_TO_FETCH)?;
        let held = parse_held(&listed);
        let branch = ticket.map(|t| format!("refs/heads/{}", ticket_branch(t)));
        self.repos
            .on(project, &["symbolic-ref", "HEAD", &held.main])?;
        let specs: Vec<String> = [Some(&held.main), branch.as_ref()]
            .into_iter()
            .flatten()
            .filter(|name| held.names.contains(*name))
            .chain(
                held.names
                    .iter()
                    .filter(|n| n.starts_with("refs/kept/") && safe_ref(n)),
            )
            .map(|name| format!("+{name}:{name}"))
            .collect();
        if let Some(branch) = branch.as_ref().filter(|b| !held.names.contains(*b)) {
            // Left from before the request was started again.
            self.repos.on(project, &["update-ref", "-d", branch])?;
        }
        if specs.is_empty() {
            return Ok(());
        }
        let dir = self.repos.git_dir(project)?;
        let mut args = vec![
            dir.as_str(),
            "fetch",
            "--quiet",
            "--no-tags",
            "--no-write-fetch-head",
            "--",
            &url,
        ];
        args.extend(specs.iter().map(String::as_str));
        self.git(&args, TOO_LARGE_TO_FETCH).map(|_| ())
    }

    /// Sends the request's branch, as the worker's copy has it, to the kernel.
    /// [`AdapterError::Unavailable`] says to try again, [`AdapterError::Refused`] not to.
    pub fn push(&self, project: &ProjectId, ticket: &TicketId) -> Result<(), AdapterError> {
        let dir = self.repos.git_dir(project)?;
        let url = self.url(project);
        let branch = format!("refs/heads/{}", ticket_branch(ticket));
        let spec = format!("+{branch}:{branch}");
        let args = [dir.as_str(), "push", "--quiet", "--", &url, &spec];
        self.git(&args, TOO_LARGE_TO_SEND).map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_main_branch_with_an_unusable_name_is_not_taken() {
        let held = parse_held(b"ref: refs/heads/-x\tHEAD\nabc\trefs/heads/main\nodd line\n");
        assert_eq!(held.main, "refs/heads/main");
        assert_eq!(held.names, ["refs/heads/main"]);
        let held = parse_held(b"ref: refs/heads/trunk\tHEAD\n");
        assert_eq!(held.main, "refs/heads/trunk");
    }
}
