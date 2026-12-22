//! A stand-in provider for the tests, served by the same `wire` setup uses.

use std::sync::Arc;
use std::thread;
use wire::{Bound, Limits, Listen, Request, Response};

/// A provider that accepts one key in `x-api-key` and refuses every other.
/// It lives as long as the test program.
pub fn provider(good_key: &'static str) -> String {
    let handler = move |request: Request| {
        let bearer = format!("Bearer {good_key}");
        if request.headers.get("x-api-key") == Some(good_key)
            || request.headers.get("authorization") == Some(bearer.as_str())
        {
            Response::bytes(200, "application/json", r#"{"data":[{"id":"model-a"}]}"#)
        } else {
            Response::bytes(401, "application/json", "{}")
        }
    };
    let server = wire::serve(
        Listen::Tcp("127.0.0.1:0".parse().unwrap()),
        Limits::default(),
        Arc::new(handler),
    )
    .unwrap();
    let Bound::Tcp(address) = server.address() else {
        panic!("not a TCP address");
    };
    thread::spawn(move || {
        let _server = server;
        loop {
            thread::park();
        }
    });
    format!("http://{address}/v1/models")
}

/// One declared option: a key for the stub provider at `url`.
#[allow(dead_code)]
pub fn catalogue(url: &str) -> providers::Catalogue {
    let text = format!(
        r#"
adapter = "claude-code"
kind = "runtime"
checked = "test"
[[option]]
id = "claude-code.test_key"
provider = "test-provider"
mode = "api_key"
label = "Test key"
summary = "A key for the stub provider."
expiry = "none"
env = "TEST_KEY"
[option.login]
kind = "secret"
fields = [{{ name = "api_key", label = "API key" }}]
[option.revoke_hint]
page = "https://example.com/keys"
menu_path = "The stub provider's key page"
[option.probe]
kind = "http"
says = "Asks the stand-in."
url = "{url}"
auth_header = "x-api-key"
list_pointer = "/data"
list_key = "id"
"#
    );
    providers::Catalogue::from_files(&[("test.toml", &text)]).unwrap()
}
