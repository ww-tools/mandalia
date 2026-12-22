//! Who may call.

use crate::support::{As, Kit, SHELL};
use api::TokenRole;
use api::routes::{ROUTES, Role};
use domain::names;
use domain::time::Span;
use serde_json::json;

fn sample(path: &str) -> String {
    path.replace("{code}", "nothing")
        .replace("{id}", "x-1")
        .replace("{step}", "s-1")
        .replace("{pipeline}", "scan")
        .replace("{version}", "999")
        .replace("{name}", "runtime.nobody.api_key")
        .replace("{hash}", &"0".repeat(64))
}

#[test]
fn every_route_answers_every_kind_of_caller_as_its_role_says() {
    let kit = Kit::new();
    let runner = kit.api().issue_token(TokenRole::Runner, None).unwrap();
    let module = kit.api().issue_token(TokenRole::Module, None).unwrap();
    let session = kit.sign_in();
    // A worker's token has its full role once a worker has registered with it.
    let joining = concat!(
        r#"{"labels":[],"capacity":1,"modes":["native"],"holds_credentials":false,"version":""#,
        env!("CARGO_PKG_VERSION"),
        r#""}"#
    )
    .as_bytes();
    let bearer = As::Bearer(runner.clone());
    kit.request("POST", "/runner/v1/register", &bearer, &[], joining)
        .ok();
    let callers: [(&str, As); 6] = [
        ("nobody", As::Nobody),
        ("admin", As::Admin),
        ("window", As::Window(session)),
        ("shell", As::Bearer(SHELL.to_string())),
        ("runner", As::Bearer(runner)),
        ("module", As::Bearer(module)),
    ];
    for route in ROUTES {
        for (name, who) in &callers {
            let allowed = match route.role {
                Role::Public => true,
                Role::Window => matches!(*name, "admin" | "window"),
                Role::Admin => {
                    *name == "admin" || (*name == "shell" && route.path == "/api/v1/session/grant")
                }
                Role::Runner => *name == "runner",
            };
            let path = sample(route.path);
            let status = if route.path == "/api/v1/stream" {
                kit.open(&path, who, &[]).status
            } else {
                kit.request(route.method, &path, who, &[], b"").status
            };
            let what = format!("{name} {} {}", route.method, route.path);
            if route.path == "/enter/{code}" {
                assert_eq!(status, 401, "{what}");
            } else if allowed {
                assert!(
                    status != 401 && status != 403 && status < 500 || route.path == "/readyz",
                    "{what}: {status}"
                );
            } else if *name == "nobody" {
                assert_eq!(status, 401, "{what}");
            } else {
                assert_eq!(status, 403, "{what}");
            }
        }
    }
}

#[test]
fn without_a_credential_there_is_one_sentence() {
    let kit = Kit::new();
    let sentence = format!("Open {} from its icon.", names::PRODUCT);
    for path in [
        "/",
        "/assets/app.js",
        "/api/v1/status",
        "/api/v1/nothing",
        "/api/v1/projects",
    ] {
        let got = kit.request("GET", path, &As::Nobody, &[], b"");
        assert_eq!(got.status, 401, "{path}");
        assert!(
            String::from_utf8_lossy(&got.body).contains(&sentence),
            "{path}"
        );
    }
    let wrong = As::Bearer("not-a-token".to_string());
    assert_eq!(
        kit.request("GET", "/api/v1/status", &wrong, &[], b"")
            .status,
        401
    );
    // The workers' listener serves nothing else, and the app's listener nothing of theirs.
    assert_eq!(
        kit.request_on(true, "GET", "/api/v1/status", &As::Admin, &[], b"")
            .status,
        404
    );
    assert_eq!(
        kit.request_on(true, "GET", "/", &As::Admin, &[], b"")
            .status,
        404
    );
    assert_eq!(
        kit.request_on(false, "POST", "/runner/v1/claim", &As::Admin, &[], b"{}")
            .status,
        404
    );
}

#[test]
fn a_single_use_address_works_once_and_for_a_minute() {
    let kit = Kit::new();
    let shell = As::Bearer(SHELL.to_string());
    let url = kit
        .request("POST", "/api/v1/session/grant", &shell, &[], b"")
        .ok()["url"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(kit.request("GET", &url, &As::Nobody, &[], b"").status, 303);
    let again = kit.request("GET", &url, &As::Nobody, &[], b"");
    assert_eq!(again.status, 401);
    assert!(again.headers.get("set-cookie").is_none());

    let late = kit.post("/api/v1/session/grant", &json!({})).ok()["url"]
        .as_str()
        .unwrap()
        .to_string();
    kit.advance(Span::from_secs(61));
    assert_eq!(kit.request("GET", &late, &As::Nobody, &[], b"").status, 401);
}

#[test]
fn a_change_with_the_cookie_needs_the_header_and_the_own_origin() {
    let kit = Kit::new();
    let session = kit.sign_in();
    let window = As::Window(session.clone());
    assert_eq!(
        kit.request("GET", "/api/v1/status", &window, &[], b"")
            .status,
        200
    );
    for headers in [
        [("x-window", "0")],
        [("origin", "http://example.test")],
        [("origin", "null")],
        [("host", "example.test")],
    ] {
        let got = kit.request("POST", "/api/v1/pause", &window, &headers, b"");
        assert_eq!(got.status, 403, "{headers:?}");
    }
    let cookie = format!("session={session}");
    let bare = kit.request(
        "POST",
        "/api/v1/pause",
        &As::Nobody,
        &[("cookie", &cookie)],
        b"",
    );
    assert_eq!(bare.status, 403);
    assert!(!kit.engine.read(|s| s.is_paused()));
    assert_eq!(
        kit.request("POST", "/api/v1/pause", &window, &[], b"").ok()["paused"],
        true
    );
}

#[test]
fn the_sign_in_survives_a_restart_and_no_secret_is_logged_or_answered() {
    let mut kit = Kit::new();
    let session = kit.sign_in();
    let runner = kit.post("/api/v1/runners/tokens", &json!({})).ok()["token"]
        .as_str()
        .unwrap()
        .to_string();
    kit.restart_api();
    let window = As::Window(session.clone());
    assert_eq!(
        kit.request("GET", "/api/v1/status", &window, &[], b"")
            .status,
        200
    );
    let mut seen = kit.log.lock().unwrap().join("\n");
    for path in [
        "/api/v1/status",
        "/api/v1/about",
        "/api/v1/activity",
        "/api/v1/projects",
    ] {
        seen.push_str(&String::from_utf8_lossy(&kit.get(path).body));
    }
    seen.push_str(&std::fs::read_to_string(kit.dir.join("data/api-auth.json")).unwrap());
    for secret in [session.as_str(), runner.as_str(), kit.admin.as_str(), SHELL] {
        assert!(!seen.contains(secret), "a secret was written down");
    }
    assert!(seen.contains("route=/api/v1/session/grant"), "{seen}");
}

#[test]
fn the_interface_files_are_served_and_nothing_outside_them() {
    let kit = Kit::new();
    let script = kit.get("/assets/app.js");
    assert_eq!(script.status, 200);
    assert!(
        script
            .headers
            .get("content-type")
            .unwrap()
            .starts_with("text/javascript")
    );
    for path in ["/", "/projects/demo", "/assets", "/assets/"] {
        let got = kit.get(path);
        assert_eq!(got.body, b"<!DOCTYPE html>the page", "{path}");
    }
    for path in [
        "/../outside/secret.txt",
        "/%2e%2e/outside/secret.txt",
        "/assets/..%2f..%2foutside/secret.txt",
        "/assets/%5c..%5c..%5coutside%5csecret.txt",
        "//etc/passwd",
        "/%00",
    ] {
        let got = kit.get(path);
        assert!(
            !String::from_utf8_lossy(&got.body).contains("outside-canary"),
            "{path}"
        );
        assert!(
            !String::from_utf8_lossy(&got.body).contains("root:"),
            "{path}"
        );
    }
    assert_eq!(kit.request("POST", "/", &As::Admin, &[], b"").status, 404);
}

#[cfg(unix)]
#[test]
fn a_link_out_of_the_interface_folder_is_not_followed() {
    let kit = Kit::new();
    std::os::unix::fs::symlink(
        kit.dir.join("outside/secret.txt"),
        kit.dir.join("web/link.txt"),
    )
    .unwrap();
    assert_eq!(kit.get("/link.txt").body, b"<!DOCTYPE html>the page");
}
