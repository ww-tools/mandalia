//! Git's "smart HTTP" for runners on other computers: one request is handed to
//! `git http-backend`. Whoever calls this has already decided who the caller is and whether
//! it may push. A push can only write ticket branches, never `main`. The whole request and
//! answer are held in memory.

use crate::git::Git;
use crate::proc;
use crate::repos::Repos;
use domain::types::ProjectId;

const ANSWER_CAP: usize = 256 * 1024 * 1024;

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

/// Answers one request. Never fails: what goes wrong becomes a status.
pub fn serve_git(repos: &Repos, request: GitRequest<'_>, may_push: bool) -> GitResponse {
    let Some(project) = route(request.method, request.path, request.query) else {
        return plain(404, "There is nothing here.");
    };
    if repos.git_dir(&project).is_err() {
        return plain(404, "There is no such project.");
    }
    let mut command = Git::command();
    let push = format!("http.receivepack={may_push}");
    for setting in [
        push.as_str(),
        "http.uploadpack=true",
        "receive.hideRefs=refs/",
        "receive.hideRefs=!refs/heads/t/",
        "receive.denyDeletes=true",
        "receive.fsckObjects=true",
    ] {
        command.args(["-c", setting]);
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
    match proc::run(command, request.body, repos.git.limit(), ANSWER_CAP) {
        Ok(done) => parse_cgi(&done.stdout)
            .unwrap_or_else(|| plain(500, "The saved code could not be read.")),
        Err(_) => plain(503, "The saved code could not be read in time."),
    }
}

#[cfg(test)]
#[path = "t_smart_http.rs"]
mod tests;
