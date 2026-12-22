//! Smart HTTP with a real git client on loopback, served by `wire`.

use super::*;
use crate::remote::Remote;
use crate::testutil::{Temp, commit, imported, project, run_in};
use engine::AdapterError;
use proptest::prelude::*;
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use wire::{Body, Limits, Listen, Request, Response, Server};

fn ticket(id: &str) -> TicketId {
    TicketId::parse(id).unwrap()
}

/// A server of the project; `push` are the tickets the caller works on. The sizes of the
/// bodies of pushes are noted.
fn server(repos: Repos, push: &[&str]) -> (Server, String) {
    let (server, url, _) = noting(repos, push, ANSWER_CAP);
    (server, url)
}

fn noting(repos: Repos, push: &[&str], cap: usize) -> (Server, String, Arc<Mutex<Vec<usize>>>) {
    taking(repos, push, cap, Limits::default().body_bytes)
}

/// The same, with a listener that takes bodies of at most `body_bytes`.
fn taking(
    repos: Repos,
    push: &[&str],
    cap: usize,
    body_bytes: usize,
) -> (Server, String, Arc<Mutex<Vec<usize>>>) {
    let push: Vec<TicketId> = push.iter().map(|id| ticket(id)).collect();
    let pushed: Arc<Mutex<Vec<usize>>> = Arc::default();
    let sizes = Arc::clone(&pushed);
    let handler = move |request: Request| {
        // Only a caller with the worker's sign-in is served.
        if request
            .headers
            .get("authorization")
            .is_some_and(|a| a != "Bearer canary-token")
        {
            return Response::bytes(403, "text/plain", "no");
        }
        if request.path.ends_with("/git-receive-pack") {
            sizes.lock().unwrap().push(request.body.len());
        }
        let answer = within(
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
            &push,
            cap,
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
    let limits = Limits {
        body_bytes,
        ..Limits::default()
    };
    let server = wire::serve(listen, limits, Arc::new(handler)).unwrap();
    let wire::Bound::Tcp(at) = server.address() else {
        panic!("not a port");
    };
    (server, format!("http://{at}/my-site.git"), pushed)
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
    let (_server, url) = server(repos.clone(), &["APP-9"]);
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
        // Another ticket's branch, one whose name starts the same, and one below it.
        "HEAD:refs/heads/t/APP-8",
        "HEAD:refs/heads/t/APP-90",
        "HEAD:refs/heads/t/APP-9/x",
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
    let (_server, url) = server(repos.clone(), &[]);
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
        let push = [ticket("APP-9")];
        assert_eq!(serve_git(&repos, request, &push).status, 404, "{path}");
    }
}

/// One packet line.
fn packet(text: &str) -> Vec<u8> {
    format!("{:04x}{text}", text.len() + 4).into_bytes()
}

#[test]
fn a_push_is_refused_from_its_commands_alone() {
    let temp = Temp::new();
    let repos = imported(&temp);
    let (zero, one) = ("0".repeat(40), "1".repeat(40));
    let command = |name: &str| packet(&format!("{zero} {one} {name}\0 report-status\n"));
    let ask = |body: Vec<u8>, encoding: Option<&str>| {
        let request = GitRequest {
            method: "POST",
            path: "/my-site.git/git-receive-pack",
            content_type: Some("application/x-git-receive-pack-request"),
            content_encoding: encoding,
            body,
            ..GitRequest::default()
        };
        serve_git(&repos, request, &[ticket("APP-9")]).status
    };
    let flush = b"0000".to_vec();
    for name in [
        "refs/heads/main",
        "refs/heads/t/APP-8",
        "refs/heads/t/APP-90",
    ] {
        assert_eq!(
            ask([command(name), flush.clone()].concat(), None),
            403,
            "{name}"
        );
    }
    let mine = command("refs/heads/t/APP-9");
    let both = [mine.clone(), command("refs/heads/main"), flush.clone()].concat();
    assert_eq!(
        ask(both, None),
        403,
        "one good name does not carry a bad one"
    );
    for odd in [packet("shallow x\n"), packet("push-cert\0"), b"zz".to_vec()] {
        assert_eq!(ask([odd, flush.clone()].concat(), None), 403);
    }
    assert_eq!(ask(Vec::new(), None), 403);
    let fine = [mine, flush.clone()].concat();
    assert_eq!(
        ask(fine.clone(), Some("gzip")),
        403,
        "a packed body cannot be read"
    );
    // The empty request git sends first to see whether it may.
    assert_eq!(ask(flush, None), 200);
}

#[test]
fn an_answer_over_the_cap_is_refused_and_not_cut() {
    let temp = Temp::new();
    let repos = imported(&temp);
    let (_server, url, _) = noting(repos, &[], 64);
    let copy = temp.path().join("copy");
    assert!(!client(&["clone", "-q", &url, copy.to_str().unwrap()]));
    assert!(!copy.exists());
}

/// A worker's copy in a folder of its own, reaching the server.
fn worker(temp: &Temp, url: &str) -> (Remote, Repos) {
    let own = Repos::new(&temp.path().join("worker"), Duration::from_secs(60));
    let base = url.strip_suffix("/my-site.git").unwrap();
    (Remote::new(own.clone(), base, "canary-token"), own)
}

#[test]
fn a_worker_keeps_a_copy_and_sends_its_branch_without_the_history() {
    let temp = Temp::new();
    let kernel = imported(&temp);
    let (_server, url, pushed) = noting(kernel.clone(), &["APP-9"], ANSWER_CAP);
    let (remote, own) = worker(&temp, &url);
    // The sign-in is what gets a worker served.
    let base = url.strip_suffix("/my-site.git").unwrap();
    let stranger = Remote::new(own.clone(), base, "canary-other");
    let no = stranger.sync(&project(), Some(&ticket("APP-9")));
    assert!(matches!(no, Err(AdapterError::Refused(_))), "{no:?}");
    let away = Remote::new(own.clone(), "http://127.0.0.1:1", "canary-token");
    let no = away.sync(&project(), Some(&ticket("APP-9")));
    assert!(matches!(no, Err(AdapterError::Unavailable(_))), "{no:?}");
    remote.sync(&project(), Some(&ticket("APP-9"))).unwrap();
    assert_eq!(
        own.main(&project()).unwrap(),
        kernel.main(&project()).unwrap()
    );

    // A commit on the request's branch, made as a workspace of the worker would.
    let bare = own.bare(&project());
    let work = temp.path().join("workspace");
    crate::testutil::git()
        .text(&[
            "clone",
            "-q",
            bare.to_str().unwrap(),
            work.to_str().unwrap(),
        ])
        .unwrap();
    let head = commit(&work, "new.txt", "n");
    run_in(&work, &["push", "-q", "origin", "HEAD:refs/heads/t/APP-9"]);
    remote.push(&project(), &ticket("APP-9")).unwrap();
    assert_eq!(
        kernel.resolve(&project(), "refs/heads/t/APP-9").unwrap(),
        Some(head)
    );
    let sizes = pushed.lock().unwrap().clone();
    assert!(sizes.iter().all(|s| *s < 2000), "{sizes:?}");

    // Another ticket's branch is not sent, and the sign-in is in no file of the copy.
    run_in(&work, &["push", "-q", "origin", "HEAD:refs/heads/t/APP-8"]);
    assert!(remote.push(&project(), &ticket("APP-8")).is_err());
    assert_eq!(
        kernel.resolve(&project(), "refs/heads/t/APP-8").unwrap(),
        None
    );
    let settings = std::fs::read_to_string(bare.join("config")).unwrap();
    assert!(
        !settings.contains("canary") && !settings.contains("http"),
        "{settings}"
    );

    // Work that belongs to no request brings the main branch alone.
    remote.sync(&project(), None).unwrap();

    // A branch the kernel no longer has is not kept.
    kernel
        .on(&project(), &["update-ref", "-d", "refs/heads/t/APP-9"])
        .unwrap();
    remote.sync(&project(), Some(&ticket("APP-9"))).unwrap();
    assert_eq!(own.resolve(&project(), "refs/heads/t/APP-9").unwrap(), None);
}

#[test]
fn l24_a_worker_is_given_the_commits_kept_for_a_check() {
    let temp = Temp::new();
    let kernel = imported(&temp);
    let (_server, url, _) = noting(kernel.clone(), &["APP-9"], ANSWER_CAP);
    let (remote, own) = worker(&temp, &url);
    let main = kernel
        .resolve(&project(), "refs/heads/main")
        .unwrap()
        .unwrap();
    let name = format!("refs/kept/{main}");
    kernel
        .on(&project(), &["update-ref", &name, main.as_str()])
        .unwrap();
    remote.sync(&project(), Some(&ticket("APP-9"))).unwrap();
    assert_eq!(own.resolve(&project(), &name).unwrap(), Some(main));
}

#[test]
fn a_project_too_large_for_a_worker_is_said_in_plain_words() {
    let temp = Temp::new();
    let (_server, url, _) = noting(imported(&temp), &[], 64);
    let (remote, _) = worker(&temp, &url);
    let why = remote.sync(&project(), Some(&ticket("APP-9"))).unwrap_err();
    let text = format!("{why:?}");
    assert!(
        text.contains("256 MB") && !text.contains("canary"),
        "{text}"
    );
}

/// A server that gives every request the same answer and notes the sign-ins it was offered,
/// and whether the worker's key was in the arguments of any program while it was asked.
fn saying(
    status: u16,
    headers: Vec<(&'static str, String)>,
) -> (Server, String, Arc<Mutex<Vec<String>>>) {
    let seen: Arc<Mutex<Vec<String>>> = Arc::default();
    let noted = Arc::clone(&seen);
    let handler = move |request: Request| {
        let offered = request.headers.get("authorization").unwrap_or("none");
        noted.lock().unwrap().push(offered.to_string());
        #[cfg(target_os = "linux")]
        for entry in std::fs::read_dir("/proc").unwrap().flatten() {
            let arguments = std::fs::read(entry.path().join("cmdline")).unwrap_or_default();
            if String::from_utf8_lossy(&arguments).contains("canary-token") {
                noted.lock().unwrap().push("in an argument".to_string());
            }
        }
        let mut answer = Response::bytes(status, "text/plain", "no");
        for (name, value) in &headers {
            answer.headers.add(*name, value.clone());
        }
        answer
    };
    let server = wire::serve(
        Listen::Tcp("127.0.0.1:0".parse().unwrap()),
        Limits::default(),
        Arc::new(handler),
    )
    .unwrap();
    let wire::Bound::Tcp(at) = server.address() else {
        panic!("not on loopback");
    };
    (server, format!("http://{at}/my-site.git"), seen)
}

#[test]
fn a_no_from_the_kernel_is_not_asked_again_and_anything_else_is() {
    let temp = Temp::new();
    for (status, final_answer) in [
        (401, true),
        (403, true),
        (404, true),
        (503, false),
        (500, false),
    ] {
        let (_server, url, _) = saying(status, Vec::new());
        let (remote, _) = worker(&temp, &url);
        let why = remote.sync(&project(), Some(&ticket("APP-9"))).unwrap_err();
        assert_eq!(
            matches!(why, AdapterError::Refused(_)),
            final_answer,
            "{status}: {why:?}"
        );
        assert!(!format!("{why:?}").contains("canary"), "{why:?}");
    }
}

#[test]
fn a_redirect_does_not_take_the_sign_in_elsewhere() {
    let temp = Temp::new();
    let (_other, elsewhere, there) = saying(200, Vec::new());
    for status in [301, 302, 307] {
        let to = format!("{elsewhere}/info/refs?service=git-upload-pack");
        let (_server, url, here) = saying(status, vec![("location", to)]);
        let (remote, _) = worker(&temp, &url);
        assert!(remote.sync(&project(), Some(&ticket("APP-9"))).is_err());
        assert_eq!(*here.lock().unwrap(), ["Bearer canary-token"], "{status}");
    }
    assert_eq!(*there.lock().unwrap(), Vec::<String>::new());
}

#[test]
fn a_push_over_the_size_limit_is_said_in_plain_words_and_not_tried_again() {
    let temp = Temp::new();
    let (_server, url, _) = taking(imported(&temp), &["APP-9"], ANSWER_CAP, 128 * 1024);
    let (remote, own) = worker(&temp, &url);
    remote.sync(&project(), Some(&ticket("APP-9"))).unwrap();
    let work = temp.path().join("workspace");
    let bare = own.bare(&project());
    crate::testutil::git()
        .text(&[
            "clone",
            "-q",
            bare.to_str().unwrap(),
            work.to_str().unwrap(),
        ])
        .unwrap();
    // Text that does not pack small.
    let mut state = 1_u64;
    let big: String = (0..2_000_000)
        .map(|_| {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1);
            char::from(b'!' + u8::try_from((state >> 33) % 90).unwrap())
        })
        .collect();
    commit(&work, "big.txt", &big);
    run_in(&work, &["push", "-q", "origin", "HEAD:refs/heads/t/APP-9"]);
    let why = remote.push(&project(), &ticket("APP-9")).unwrap_err();
    assert!(matches!(why, AdapterError::Refused(_)), "{why:?}");
    assert!(format!("{why:?}").contains("64 MB"), "{why:?}");
}

#[test]
fn a_packed_request_that_could_grow_very_large_is_refused_before_git() {
    let temp = Temp::new();
    let repos = imported(&temp);
    let ask = |length: usize| {
        let request = GitRequest {
            method: "POST",
            path: "/my-site.git/git-upload-pack",
            content_type: Some("application/x-git-upload-pack-request"),
            content_encoding: Some("gzip"),
            body: vec![0; length],
            ..GitRequest::default()
        };
        serve_git(&repos, request, &[]).status
    };
    assert_eq!(ask(PACKED_CAP + 1), 413);
    assert_ne!(ask(100), 413);
}

#[test]
fn what_the_kernel_keeps_for_itself_is_not_listed_to_a_worker() {
    let temp = Temp::new();
    let repos = imported(&temp);
    let main = repos.main(&project()).unwrap().commit;
    for name in ["refs/salvage/APP-9/x", "refs/candidates/APP-9"] {
        repos
            .on(&project(), &["update-ref", name, main.as_str()])
            .unwrap();
    }
    let (_server, url) = server(repos, &["APP-9"]);
    let mut command: Command = Git::command();
    command.args(["-c", "protocol.http.allow=always", "ls-remote", &url]);
    let done = proc::run(command, Vec::new(), Duration::from_secs(60), 1 << 20).unwrap();
    let listed = String::from_utf8_lossy(&done.stdout);
    assert!(listed.contains("refs/heads/main"), "{listed}");
    assert!(
        !listed.contains("salvage") && !listed.contains("candidates"),
        "{listed}"
    );
}

proptest! {
    #[test]
    fn fuzz_push_commands(bytes in proptest::collection::vec(any::<u8>(), 0..300)) {
        let _ = wanted_refs(&bytes);
    }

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
