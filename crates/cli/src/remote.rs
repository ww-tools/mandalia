//! The commands that are a request to the running kernel.

use crate::failure::Failure;
use crate::kernel::{Kernel, refusal};
use crate::make::{Make, Parsed};
use crate::output::{out, raw};
use crate::plain::{Show, clean, render};
use serde_json::Value;

/// A part of an address with everything but letters, digits and `-._~` written as bytes.
pub(crate) fn encode(text: &str) -> String {
    text.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
                char::from(b).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

/// The path of a route with each `{name}` filled from the next word.
fn fill(path: &str, parsed: &mut Parsed) -> Result<String, Failure> {
    let mut parts = Vec::new();
    for part in path.split('/') {
        if part.starts_with('{') {
            let what = part.trim_matches(['{', '}']).to_uppercase();
            parts.push(encode(&parsed.word(&what)?));
        } else {
            parts.push(part.to_string());
        }
    }
    Ok(parts.join("/"))
}

pub(crate) fn run(
    kernel: &Kernel,
    route: (&str, &str),
    make: Make,
    show: Show,
    mut parsed: Parsed,
    json: bool,
) -> Result<u8, Failure> {
    let (method, pattern) = route;
    let mut path = fill(pattern, &mut parsed)?;
    let sent = make(&mut parsed, kernel, &path)?;
    if !parsed.words.is_empty() {
        return Err("there is a word here that is not understood. Try: mandalia help".into());
    }
    for (i, (name, value)) in sent.query.iter().enumerate() {
        let joint = if i == 0 { '?' } else { '&' };
        path.push_str(&format!("{joint}{name}={}", encode(value)));
    }
    let numbered = api::routes::ROUTES
        .iter()
        .any(|r| r.method == method && r.path == pattern && r.command);
    let reply = if numbered {
        kernel.command(method, &path, sent.body)?
    } else {
        kernel.send(method, &path, sent.body)?
    };
    if json {
        raw(&reply.body);
        out("");
    }
    if reply.status != 200 {
        let mut failure = refusal(reply.status, &reply.body);
        if json {
            failure.message.clear();
        }
        return Err(failure);
    }
    if !json {
        let value: Value = serde_json::from_slice(&reply.body)
            .map_err(|_| Failure::from("the answer could not be read"))?;
        for line in render(show, &value, sent.wanted.as_deref()) {
            out(line);
        }
    }
    Ok(0)
}

/// Follows the event stream. With `count`, stops after that many events.
pub(crate) fn watch(kernel: &Kernel, count: Option<u64>, json: bool) -> Result<u8, Failure> {
    let mut stream = kernel.open("/api/v1/stream")?;
    if stream.status != 200 {
        return Err(Failure::refused("The events cannot be followed just now."));
    }
    let mut seen = 0;
    while count.is_none_or(|n| seen < n) {
        let line = stream
            .next_line()
            .map_err(|_| Failure::from("the connection to mandalia was lost"))?;
        let Some(line) = line else {
            break;
        };
        let Some(data) = line.strip_prefix("data: ") else {
            continue;
        };
        let value: Value = serde_json::from_str(data).unwrap_or_default();
        // The regular tick carries no number; only events are shown and counted.
        let Some(seq) = value["seq"].as_u64() else {
            continue;
        };
        if json {
            out(data);
        } else {
            let text = |name: &str| value[name].as_str().unwrap_or("").to_string();
            out(clean(&format!(
                "{seq}  {}  {}  {}",
                text("at"),
                text("stream"),
                text("summary")
            )));
        }
        seen += 1;
    }
    Ok(0)
}

pub(crate) fn blob(kernel: &Kernel, hash: &str) -> Result<u8, Failure> {
    let reply = kernel.send(
        "GET",
        &format!("/api/v1/blobs/{}", encode(hash)),
        Vec::new(),
    )?;
    if reply.status != 200 {
        return Err(refusal(reply.status, &reply.body));
    }
    raw(&reply.body);
    Ok(0)
}
