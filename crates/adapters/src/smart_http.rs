//! Git's "smart HTTP" for workers of their own (ADR 0014): one request is handed to
//! `git http-backend`. Whoever calls this has already decided who the caller is, that it may
//! read the project, and for which tickets it works. A push that names anything but the branch
//! of one of those tickets is refused before git starts, and git itself is told the same.
//! `main` is never written. The whole request and answer are held in memory, within a cap.

use crate::git::Git;
use crate::proc;
use crate::repos::{Repos, ticket_branch};
use domain::types::{ProjectId, TicketId};

/// The most one push may send.
pub const PUSH_CAP: usize = 64 * 1024 * 1024;
/// The most one answer to a fetch or clone may be.
pub(crate) const ANSWER_CAP: usize = 256 * 1024 * 1024;
/// The most a packed (gzip) request of a fetch may be. git unpacks it as it goes, up to about a
/// thousand times this, and keeps some of what it reads.
const PACKED_CAP: usize = 128 * 1024;

/// What the server received, after the prefix that led here (`/runner/v1/git`).
#[derive(Clone, Debug, Default)]
pub struct GitRequest<'a> {
    pub method: &'a str,
    /// For example `/my-site.git/info/refs`.
    pub path: &'a str,
    pub query: &'a str,
    pub content_type: Option<&'a str>,
    pub content_encoding: Option<&'a str>,
    /// The `Git-Protocol` header.
    pub protocol: Option<&'a str>,
    pub body: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

fn plain(status: u16, message: &str) -> GitResponse {
    GitResponse {
        status,
        headers: vec![("content-type".into(), "text/plain".into())],
        body: message.as_bytes().to_vec(),
    }
}

/// The three kinds of request git makes, and the project they are about.
fn route(method: &str, path: &str, query: &str) -> Option<ProjectId> {
    let (repository, rest) = path.strip_prefix('/')?.split_once('/')?;
    let project = ProjectId::parse(repository.strip_suffix(".git")?).ok()?;
    let known = match (method, rest) {
        ("GET", "info/refs") => {
            query == "service=git-upload-pack" || query == "service=git-receive-pack"
        }
        ("POST", "git-upload-pack" | "git-receive-pack") => query.is_empty(),
        _ => false,
    };
    known.then_some(project)
}

/// A CGI answer: header lines, an empty line, the body.
fn parse_cgi(out: &[u8]) -> Option<GitResponse> {
    let mut status = 200;
    let mut headers = Vec::new();
    let mut rest = out;
    loop {
        let end = rest.iter().position(|b| *b == b'\n')?;
        let line = std::str::from_utf8(&rest[..end])
            .ok()?
            .trim_end_matches('\r');
        rest = &rest[end + 1..];
        if line.is_empty() {
            break;
        }
        let (name, value) = line.split_once(':')?;
        let (name, value) = (name.to_ascii_lowercase(), value.trim().to_string());
        if name == "status" {
            status = value.split(' ').next()?.parse().ok()?;
        } else {
            headers.push((name, value));
        }
    }
    (100..600).contains(&status).then(|| GitResponse {
        status,
        headers,
        body: rest.to_vec(),
    })
}

/// The names of the refs a push wants to write, from the commands at the start of its body
/// (`<old> <new> <name>` in git's packet lines, ended by an empty packet). `None` when the
/// body says anything else: a signed or shallow push is not taken.
fn wanted_refs(body: &[u8]) -> Option<Vec<&str>> {
    let id =
        |text: &str| matches!(text.len(), 40 | 64) && text.bytes().all(|b| b.is_ascii_hexdigit());
    let mut names = Vec::new();
    let mut rest = body;
    loop {
        let length = std::str::from_utf8(rest.get(..4)?).ok()?;
        if !length.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let length = usize::from_str_radix(length, 16).ok()?;
        if length == 0 {
            return Some(names);
        }
        let line = rest.get(4..length)?;
        rest = &rest[length..];
        // What follows a zero byte on the first line is what the sender can do.
        let line = line.split(|b| *b == 0).next()?;
        let line = std::str::from_utf8(line).ok()?.trim_end_matches('\n');
        let mut words = line.split(' ');
        let (old, new, name) = (words.next()?, words.next()?, words.next()?);
        if !id(old) || !id(new) || words.next().is_some() {
            return None;
        }
        names.push(name);
    }
}

/// Answers one request. `push` are the tickets whose branches the caller may write; none
/// means it may only read. Never fails: what goes wrong becomes a status.
pub fn serve_git(repos: &Repos, request: GitRequest<'_>, push: &[TicketId]) -> GitResponse {
    within(repos, request, push, ANSWER_CAP)
}

fn within(repos: &Repos, request: GitRequest<'_>, push: &[TicketId], cap: usize) -> GitResponse {
    let Some(project) = route(request.method, request.path, request.query) else {
        return plain(404, "There is nothing here.");
    };
    let Ok(main) = repos.main_ref(&project) else {
        return plain(404, "There is no such project.");
    };
    let packed = request.content_encoding.is_some() && request.body.len() > PACKED_CAP;
    if packed {
        return plain(413, "That request is larger than the server takes.");
    }
    let allowed: Vec<String> = push
        .iter()
        .map(|ticket| format!("refs/heads/{}", ticket_branch(ticket)))
        .filter(|name| *name != main)
        .collect();
    let writing = request.method == "POST" && request.path.ends_with("/git-receive-pack");
    if writing {
        let wanted = request
            .content_encoding
            .is_none()
            .then(|| wanted_refs(&request.body))
            .flatten();
        let ours = wanted.is_some_and(|w| w.iter().all(|n| allowed.iter().any(|a| a == n)));
        if allowed.is_empty() || !ours {
            return plain(403, "Only the branch of the request in hand may be sent.");
        }
    }
    let mut command = Git::command();
    let may_push = format!("http.receivepack={}", !allowed.is_empty());
    for setting in [
        may_push.as_str(),
        "http.uploadpack=true",
        // What the kernel keeps for itself: commits set aside, and candidates for main.
        "uploadpack.hideRefs=refs/salvage",
        "uploadpack.hideRefs=refs/candidates",
        "receive.hideRefs=refs/",
        "receive.denyDeletes=true",
        "receive.fsckObjects=true",
    ] {
        command.args(["-c", setting]);
    }
    for name in &allowed {
        command.args(["-c", &format!("receive.hideRefs=!{name}")]);
    }
    command.arg("http-backend");
    command
        .env("GIT_PROJECT_ROOT", repos.data_root().join("repos"))
        .env("GIT_HTTP_EXPORT_ALL", "1")
        .env("REQUEST_METHOD", request.method)
        .env("PATH_INFO", request.path)
        .env("QUERY_STRING", request.query)
        .env("REMOTE_ADDR", "127.0.0.1")
        .env("CONTENT_LENGTH", request.body.len().to_string());
    if let Some(value) = request.content_type {
        command.env("CONTENT_TYPE", value);
    }
    if let Some(value) = request.content_encoding {
        command.env("HTTP_CONTENT_ENCODING", value);
    }
    if let Some(value) = request.protocol.filter(|p| *p == "version=2") {
        command.env("GIT_PROTOCOL", value);
    }
    match proc::run(command, request.body, repos.git.limit(), cap) {
        Ok(done) => parse_cgi(&done.stdout)
            .unwrap_or_else(|| plain(500, "The saved code could not be read.")),
        Err(proc::ProcError::TooMuch) => plain(413, "The project is too large to send."),
        Err(_) => plain(503, "The saved code could not be read in time."),
    }
}

#[cfg(test)]
#[path = "t_smart_http.rs"]
mod tests;
