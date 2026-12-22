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
