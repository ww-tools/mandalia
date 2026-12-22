//! Smart HTTP with a real git client on loopback, served by `wire`.

use super::*;
use crate::testutil::{Temp, commit, imported, project, run_in};
use proptest::prelude::*;
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;
use wire::{Body, Limits, Listen, Request, Response, Server};

fn server(repos: Repos, may_push: bool) -> (Server, String) {
    let handler = move |request: Request| {
        let answer = serve_git(
            &repos,
            GitRequest {
                method: request.method.as_str(),
                path: &request.path,
                query: &request.query,
                content_type: request.headers.get("content-type"),
                content_encoding: request.headers.get("content-encoding"),
                protocol: request.headers.get("git-protocol"),
                body: request.body.clone(),
            },
            may_push,
        );
        let mut headers = wire::Headers::default();
        for (name, value) in &answer.headers {
            headers.add(name, value);
        }
        Response {
            status: answer.status,
            headers,
            body: Body::Bytes(answer.body),
        }
    };
    let listen = Listen::Tcp("127.0.0.1:0".parse().unwrap());
    let server = wire::serve(listen, Limits::default(), Arc::new(handler)).unwrap();
    let wire::Bound::Tcp(at) = server.address() else {
        panic!("not a port");
    };
    (server, format!("http://{at}/my-site.git"))
}

/// A git client as a runner elsewhere would be.
fn client(args: &[&str]) -> bool {
    let mut command: Command = Git::command();
    command
        .args(["-c", "protocol.http.allow=always"])
        .args(args);
    let done = proc::run(command, Vec::new(), Duration::from_secs(60), 1 << 20).unwrap();
    done.code == Some(0)
}

#[test]
fn a_clone_works_and_a_push_reaches_ticket_branches_only() {
    let temp = Temp::new();
    let repos = imported(&temp);
    let main = repos.main(&project()).unwrap().commit;
    let (_server, url) = server(repos.clone(), true);
    let copy = temp.path().join("copy");
    assert!(client(&["clone", "-q", &url, copy.to_str().unwrap()]));
    let made = commit(&copy, "remote.txt", "r");
    let dot_git = format!("--git-dir={}", copy.join(".git").display());
    let push = |spec: &str| client(&[&dot_git, "push", "-q", "origin", spec]);
    assert!(push("HEAD:refs/heads/t/APP-9"));
    assert_eq!(
        repos.resolve(&project(), "refs/heads/t/APP-9").unwrap(),
        Some(made)
    );
    for spec in [
        "HEAD:refs/heads/main",
        "HEAD:refs/salvage/x",
        "HEAD:refs/heads/other",
        ":refs/heads/t/APP-9",
    ] {
        assert!(!push(spec), "{spec}");
    }
    assert_eq!(repos.main(&project()).unwrap().commit, main);
    // And a fetch sees what was pushed.
    run_in(&copy, &["branch", "-q", "keep"]);
    assert!(client(&[&dot_git, "fetch", "-q", "origin"]));
}

#[test]
fn a_caller_who_may_not_push_cannot() {
    let temp = Temp::new();
    let repos = imported(&temp);
    let (_server, url) = server(repos.clone(), false);
    let copy = temp.path().join("copy");
    assert!(client(&["clone", "-q", &url, copy.to_str().unwrap()]));
    commit(&copy, "remote.txt", "r");
    let dot_git = format!("--git-dir={}", copy.join(".git").display());
    assert!(!client(&[
        &dot_git,
        "push",
        "-q",
        "origin",
        "HEAD:refs/heads/t/APP-9"
    ]));
}

#[test]
fn only_the_three_requests_of_a_known_project_are_answered() {
    let temp = Temp::new();
    let repos = imported(&temp);
    for (method, path, query) in [
        ("GET", "/my-site.git/config", ""),
        ("GET", "/my-site.git/HEAD", ""),
        ("GET", "/my-site.git/info/refs", ""),
        (
            "GET",
            "/../my-site.git/info/refs",
            "service=git-upload-pack",
        ),
        ("GET", "/other.git/info/refs", "service=git-upload-pack"),
        ("POST", "/my-site.git/../x/git-upload-pack", ""),
        ("DELETE", "/my-site.git/git-upload-pack", ""),
    ] {
        let request = GitRequest {
            method,
            path,
            query,
            ..GitRequest::default()
        };
        assert_eq!(serve_git(&repos, request, true).status, 404, "{path}");
    }
}

proptest! {
    #[test]
    fn fuzz_cgi_answers(bytes in proptest::collection::vec(any::<u8>(), 0..300)) {
        if let Some(answer) = parse_cgi(&bytes) {
            prop_assert!((100..600).contains(&answer.status));
        }
    }

    #[test]
    fn fuzz_cgi_status_lines(status in "\\PC{0,12}", body in "\\PC{0,40}") {
        let _ = parse_cgi(format!("Status: {status}\r\nA: b\r\n\r\n{body}").as_bytes());
    }

    #[test]
    fn fuzz_git_paths(path in "\\PC{0,80}", query in "\\PC{0,40}") {
        for method in ["GET", "POST"] {
            if let Some(project) = route(method, &path, &query) {
                let prefix = format!("/{project}.git/");
                prop_assert!(path.starts_with(&prefix));
            }
        }
    }
}
