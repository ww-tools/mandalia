//! The container engine, over its own socket (ADR 0003 point 3; API 1.45, ADR 0006).
//!
//! The version is read first and an engine that is too old is refused. A container is made
//! from the id of an image that is already there: this client has no call that downloads,
//! builds or loads one. Every container carries labels naming the installation, the attempt
//! and the ticket, has a memory and processor limit, no added rights, an unprivileged user
//! and, unless the step asked for it, no network.

mod logs;
mod relayed;
mod spec;
mod terminal;

pub use logs::{LogPiece, LogStream};
pub use relayed::{ListedNetwork, RelayFor, Relayed};
pub use spec::{ContainerSpec, DataRoot, Mount, Owner, STEP_GROUP, STEP_USER, SubPath};
pub use terminal::{Terminal, TerminalInput, TerminalOutput};

use domain::names::PRODUCT;
use domain::types::{AttemptId, TicketId};
use serde::{Deserialize, de::DeserializeOwned};
use std::collections::BTreeMap;
use std::fmt;
use std::time::Duration;
use wire::{Client, ClientLimits, Method, Outgoing, Target};

/// The interface version every call is made under, and the oldest engine accepted.
pub(crate) const API_VERSION: (u32, u32) = (1, 45);

/// Why a call to the engine did not work. The text is for a person.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ContainerError {
    /// The engine speaks an older version than needed.
    TooOld(String),
    /// The engine did not answer, or not in time.
    Unreachable(String),
    /// The container or image is not there.
    Missing(String),
    /// The engine said no.
    Refused { status: u16, message: String },
    /// The engine's answer made no sense.
    Unreadable(String),
    /// The log stopped in the middle.
    Cut(String),
    /// What was asked for is not allowed, so the engine was not asked.
    NotAllowed(String),
    /// A step cannot be given its connection to the AI provider, or lost it.
    NoRelay(String),
}

impl fmt::Display for ContainerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooOld(found) => write!(
                f,
                "The container engine on this computer is too old (version {found}, and {}.{} \
                 or newer is needed), so update it and try again.",
                API_VERSION.0, API_VERSION.1
            ),
            Self::Unreachable(why) => {
                write!(
                    f,
                    "The container engine on this computer did not answer: {why}"
                )
            }
            Self::Missing(what) => write!(f, "The container engine does not have it: {what}"),
            Self::Refused { message, .. } => {
                write!(f, "The container engine said no: {message}")
            }
            Self::Unreadable(what) => write!(
                f,
                "The container engine gave an answer that could not be read: {what}"
            ),
            Self::Cut(why) => write!(f, "The record of the step stopped early: {why}"),
            Self::NotAllowed(why) => write!(f, "This step cannot be started: {why}"),
            Self::NoRelay(why) => f.write_str(why),
        }
    }
}

impl std::error::Error for ContainerError {}

fn unreadable(what: &str) -> ContainerError {
    ContainerError::Unreadable(what.to_string())
}

fn is_hex(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_hexdigit())
}

/// The id of an image that is on this computer: `sha256:` and 64 hex digits. Never a tag.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImageId(String);

impl ImageId {
    pub fn parse(text: &str) -> Result<ImageId, ContainerError> {
        match text.strip_prefix("sha256:") {
            Some(hex) if hex.len() == 64 && is_hex(hex) => Ok(ImageId(text.to_string())),
            _ => Err(ContainerError::NotAllowed(
                "an image is named by its id, not by a name".to_string(),
            )),
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// A container's id as the engine gave it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct ContainerId(String);

impl ContainerId {
    pub fn parse(text: &str) -> Result<ContainerId, ContainerError> {
        if (12..=64).contains(&text.len()) && is_hex(text) {
            Ok(ContainerId(text.to_string()))
        } else {
            Err(unreadable("a container id"))
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// How a container ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Exit {
    pub code: i64,
    /// What the engine says went wrong while waiting, when it says anything.
    pub error: Option<String>,
}

#[cfg(all(test, unix))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ImageInfo {
    pub id: ImageId,
    pub os: String,
    pub architecture: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContainerInfo {
    pub id: ContainerId,
    pub image: String,
    /// `created`, `running`, `exited` and the like.
    pub status: String,
    pub running: bool,
    pub out_of_memory: bool,
    pub exit_code: i64,
    pub labels: BTreeMap<String, String>,
}

/// One container of this installation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listed {
    pub id: ContainerId,
    pub state: String,
    pub attempt: Option<AttemptId>,
    pub ticket: Option<TicketId>,
}

#[derive(Deserialize)]
struct Version {
    #[serde(rename = "ApiVersion")]
    api: String,
    #[serde(rename = "MinAPIVersion", default)]
    oldest: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Created {
    id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct WaitError {
    #[serde(default)]
    message: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Waited {
    status_code: i64,
    #[serde(default)]
    error: Option<WaitError>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Image {
    id: String,
    #[cfg(all(test, unix))]
    #[serde(default)]
    os: String,
    #[cfg(all(test, unix))]
    #[serde(default)]
    architecture: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct State {
    status: String,
    running: bool,
    #[serde(rename = "OOMKilled", default)]
    oom_killed: bool,
    #[serde(default)]
    exit_code: i64,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Config {
    #[serde(default)]
    labels: Option<BTreeMap<String, String>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Inspected {
    id: String,
    image: String,
    state: State,
    config: Config,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Summary {
    id: String,
    state: String,
    #[serde(default)]
    labels: Option<BTreeMap<String, String>>,
}

#[derive(Deserialize)]
struct Problem {
    message: String,
}

/// `(major, minor)` of `1.45`.
fn version(text: &str) -> Option<(u32, u32)> {
    let (major, minor) = text.split_once('.')?;
    Some((major.parse().ok()?, minor.parse().ok()?))
}

fn check_version(body: &[u8]) -> Result<(), ContainerError> {
    let found: Version = decode(body, "its version")?;
    let newest = version(&found.api).ok_or_else(|| unreadable("its version"))?;
    // An engine that has dropped the version used here cannot be spoken to either.
    let dropped = version(&found.oldest).is_some_and(|oldest| oldest > API_VERSION);
    if newest < API_VERSION || dropped {
        return Err(ContainerError::TooOld(found.api));
    }
    Ok(())
}

fn decode<T: DeserializeOwned>(body: &[u8], what: &str) -> Result<T, ContainerError> {
    serde_json::from_slice(body).map_err(|_| unreadable(what))
}

/// The error an engine answer of this status carries.
fn refusal(status: u16, body: &[u8]) -> ContainerError {
    let message = serde_json::from_slice::<Problem>(body)
        .map_or_else(|_| format!("answer {status}"), |p| p.message);
    let message: String = message.chars().take(300).collect();
    if status == 404 {
        ContainerError::Missing(message)
    } else {
        ContainerError::Refused { status, message }
    }
}

/// Percent-encodes a value for a query string.
fn encoded(text: &str) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// Where the engine listens, from the setting that names it.
pub fn engine_target(setting: &str) -> Target {
    #[cfg(unix)]
    {
        Target::Unix(setting.into())
    }
    #[cfg(windows)]
    {
        Target::Pipe(setting.to_string())
    }
}

fn client(total: Duration, stream_idle: Duration) -> Result<Client, ContainerError> {
    let limits = ClientLimits {
        total,
        stream_idle,
        ..ClientLimits::default()
    };
    Client::new(limits).map_err(|e| ContainerError::Unreachable(e.to_string()))
}

#[derive(Debug)]
pub struct ContainerEngine {
    target: Target,
    calls: Client,
    call_limit: Duration,
    data: DataRoot,
    instance: String,
}

fn label(name: &str) -> String {
    format!("{PRODUCT}.{name}")
}

impl ContainerEngine {
    /// Reads the engine's version and refuses one that is too old. `instance` names this
    /// installation on every container; `call_limit` bounds each ordinary call.
    pub fn connect(
        target: Target,
        data: DataRoot,
        instance: &str,
        call_limit: Duration,
    ) -> Result<ContainerEngine, ContainerError> {
        data.check()?;
        if instance.is_empty() {
            return Err(ContainerError::NotAllowed(
                "the installation has no name".to_string(),
            ));
        }
        let calls = client(call_limit, call_limit)?;
        let engine = ContainerEngine {
            target,
            calls,
            call_limit,
            data,
            instance: instance.to_string(),
        };
        let reply = engine.send(&engine.calls, Method::Get, "/version".to_string(), None)?;
        if reply.0 != 200 {
            return Err(refusal(reply.0, &reply.1));
        }
        check_version(&reply.1)?;
        Ok(engine)
    }

    fn send(
        &self,
        client: &Client,
        method: Method,
        path: String,
        json: Option<Vec<u8>>,
    ) -> Result<(u16, Vec<u8>), ContainerError> {
        let mut request = match json {
            Some(body) => Outgoing::post_json(&path, body),
            None => Outgoing::get(&path),
        };
        request.method = method;
        let reply = client
            .send(&self.target, request)
            .map_err(|e| ContainerError::Unreachable(e.to_string()))?;
        Ok((reply.status, reply.body))
    }

    fn versioned(rest: &str) -> String {
        format!("/v{}.{}{rest}", API_VERSION.0, API_VERSION.1)
    }

    /// One call under the version prefix, answered by one of the accepted statuses.
    fn call(
        &self,
        method: Method,
        rest: &str,
        json: Option<Vec<u8>>,
        accepted: &[u16],
    ) -> Result<(u16, Vec<u8>), ContainerError> {
        let (status, body) = self.send(&self.calls, method, Self::versioned(rest), json)?;
        if accepted.contains(&status) {
            Ok((status, body))
        } else {
            Err(refusal(status, &body))
        }
    }

    #[cfg(all(test, unix))]
    pub(crate) fn inspect_image(&self, image: &ImageId) -> Result<ImageInfo, ContainerError> {
        let path = format!("/images/{}/json", image.as_str());
        let (_, body) = self.call(Method::Get, &path, None, &[200])?;
        let found: Image = decode(&body, "an image")?;
        Ok(ImageInfo {
            id: ImageId::parse(&found.id).map_err(|_| unreadable("an image id"))?,
            os: found.os,
            architecture: found.architecture,
        })
    }

    /// The id of the image a name stands for, when that image is on this computer. Nothing
    /// is fetched: a name the engine does not know is `None`.
    pub fn image_named(&self, name: &str) -> Result<Option<ImageId>, ContainerError> {
        let plain = |c: char| c.is_ascii_alphanumeric() || "._-/:@".contains(c);
        let fits = !name.is_empty()
            && name.len() <= 255
            && name.starts_with(|c: char| c.is_ascii_alphanumeric())
            && !name.contains("..")
            && name.chars().all(plain);
        if !fits {
            return Ok(None);
        }
        let path = format!("/images/{name}/json");
        // 400: the engine does not take it for a name, so it has no image by it.
        let (status, body) = self.call(Method::Get, &path, None, &[200, 400, 404])?;
        if status != 200 {
            return Ok(None);
        }
        let found: Image = decode(&body, "an image")?;
        ImageId::parse(&found.id)
            .map(Some)
            .map_err(|_| unreadable("an image id"))
    }

    /// Makes a container; it does not start. An image that is not there is `Missing`: it is
    /// never fetched.
    pub fn create(&self, spec: &ContainerSpec) -> Result<ContainerId, ContainerError> {
        let body = spec.request(&self.data, &self.instance)?;
        let (_, answer) = self.call(Method::Post, "/containers/create", Some(body), &[201])?;
        let created: Created = decode(&answer, "a new container")?;
        ContainerId::parse(&created.id)
    }

    pub fn start(&self, id: &ContainerId) -> Result<(), ContainerError> {
        let path = format!("/containers/{}/start", id.as_str());
        // 304: it is running already.
        self.call(Method::Post, &path, None, &[204, 304])
            .map(|_| ())
    }

    /// Blocks until the container has ended, for at most `limit`.
    pub fn wait(&self, id: &ContainerId, limit: Duration) -> Result<Exit, ContainerError> {
        let path = format!("/containers/{}/wait?condition=not-running", id.as_str());
        let long = client(limit, limit)?;
        let (status, body) = self.send(&long, Method::Post, Self::versioned(&path), None)?;
        if status != 200 {
            return Err(refusal(status, &body));
        }
        let waited: Waited = decode(&body, "how a container ended")?;
        Ok(Exit {
            code: waited.status_code,
            error: waited.error.map(|e| e.message).filter(|m| !m.is_empty()),
        })
    }

    /// Follows the output of a container from its start until it ends. `quiet` is the
    /// longest silence before the stream is given up.
    pub fn logs(&self, id: &ContainerId, quiet: Duration) -> Result<LogStream, ContainerError> {
        let path = format!(
            "/containers/{}/logs?follow=true&stdout=true&stderr=true",
            id.as_str()
        );
        let reply = client(self.call_limit, quiet)?
            .open(&self.target, Outgoing::get(&Self::versioned(&path)))
            .map_err(|e| ContainerError::Unreachable(e.to_string()))?;
        LogStream::new(reply)
    }

    /// Stops a container at once. One that has ended or is gone is already stopped.
    pub fn kill(&self, id: &ContainerId) -> Result<(), ContainerError> {
        let path = format!("/containers/{}/kill", id.as_str());
        self.call(Method::Post, &path, None, &[204, 404, 409])
            .map(|_| ())
    }

    /// Removes a container, running or not, and its unnamed volumes. A missing one is fine.
    pub fn remove(&self, id: &ContainerId) -> Result<(), ContainerError> {
        let path = format!("/containers/{}?force=true&v=true", id.as_str());
        self.call(Method::Delete, &path, None, &[204, 404])
            .map(|_| ())
    }

    pub fn inspect(&self, id: &ContainerId) -> Result<ContainerInfo, ContainerError> {
        let path = format!("/containers/{}/json", id.as_str());
        let (_, body) = self.call(Method::Get, &path, None, &[200])?;
        let found: Inspected = decode(&body, "a container")?;
        Ok(ContainerInfo {
            id: ContainerId::parse(&found.id)?,
            image: found.image,
            status: found.state.status,
            running: found.state.running,
            out_of_memory: found.state.oom_killed,
            exit_code: found.state.exit_code,
            labels: found.config.labels.unwrap_or_default(),
        })
    }

    /// The containers of this installation, ended ones included; with `attempt`, only that
    /// attempt's.
    pub fn list(&self, attempt: Option<AttemptId>) -> Result<Vec<Listed>, ContainerError> {
        let mut labels = vec![format!("{}={}", label("instance"), self.instance)];
        if let Some(attempt) = attempt {
            labels.push(format!("{}={attempt}", label("attempt")));
        }
        let filters = serde_json::json!({ "label": labels }).to_string();
        let path = format!("/containers/json?all=true&filters={}", encoded(&filters));
        let (_, body) = self.call(Method::Get, &path, None, &[200])?;
        parse_list(&body)
    }
}

fn parse_list(body: &[u8]) -> Result<Vec<Listed>, ContainerError> {
    let found: Vec<Summary> = decode(body, "the list of containers")?;
    found
        .into_iter()
        .map(|one| {
            let labels = one.labels.unwrap_or_default();
            Ok(Listed {
                id: ContainerId::parse(&one.id)?,
                state: one.state,
                attempt: labels
                    .get(&label("attempt"))
                    .and_then(|a| AttemptId::parse(a).ok()),
                ticket: labels
                    .get(&label("ticket"))
                    .and_then(|t| TicketId::parse(t).ok()),
            })
        })
        .collect()
}

#[cfg(all(test, unix))]
mod tests;
