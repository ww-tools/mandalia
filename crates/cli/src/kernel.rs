//! The client of a running kernel. It finds the kernel through two files of the data folder:
//! the address it wrote when it started, and the sign-in key only this account can read. The
//! key is only ever sent to this computer.

use crate::failure::Failure;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::time::Duration;
use wire::{Client, ClientLimits, Method, Outgoing, Reply, StreamReply, Target};

/// Where the running kernel says it listens, under the data folder.
pub(crate) const ADDRESS_FILE: &str = "kernel.address";

/// The sign-in key of scripts, under the data folder, beside the other keys.
pub(crate) fn token_file(data: &Path) -> PathBuf {
    data.join("secrets").join("admin-token")
}

/// True while a program holds the records of this folder. An address file alone proves
/// nothing: after a kernel ends without tidying up, anyone on this computer can listen there.
pub(crate) fn running_on(data: &Path) -> bool {
    let lock = store::Layout::new(data).lock_file;
    let Ok(file) = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(lock)
    else {
        return false;
    };
    matches!(file.try_lock(), Err(std::fs::TryLockError::WouldBlock))
}

pub(crate) struct Kernel {
    client: Client,
    target: Target,
    token: String,
}

fn no_answer() -> Failure {
    Failure::from("mandalia did not answer. It may be busy; see: mandalia status".to_string())
}

fn not_running() -> Failure {
    Failure::from(
        "mandalia is not running for this data folder. Start it with: mandalia serve".to_string(),
    )
}

impl Kernel {
    pub(crate) fn connect(data: &Path) -> Result<Kernel, Failure> {
        let address =
            std::fs::read_to_string(data.join(ADDRESS_FILE)).map_err(|_| not_running())?;
        let address: SocketAddr = address.trim().parse().map_err(|_| not_running())?;
        if !address.ip().is_loopback() || !running_on(data) {
            return Err(not_running());
        }
        let token = std::fs::read_to_string(token_file(data)).map_err(|_| {
            Failure::from("the sign-in key in the data folder cannot be read".to_string())
        })?;
        let client = Client::new(ClientLimits {
            total: Duration::from_secs(120),
            response_bytes: 128 * 1024 * 1024,
            stream_idle: Duration::from_secs(60),
            ..ClientLimits::default()
        })
        .map_err(|_| Failure::from("the connection could not be prepared".to_string()))?;
        Ok(Kernel {
            client,
            target: Target::http(&address.ip().to_string(), address.port()),
            token: token.trim().to_string(),
        })
    }

    fn outgoing(&self, method: &str, path: &str, body: Vec<u8>) -> Outgoing {
        let mut request = Outgoing::get(path);
        request.method = Method::parse(method);
        request
            .headers
            .add("authorization", format!("Bearer {}", self.token));
        if !body.is_empty() {
            request.headers.add("content-type", "application/json");
        }
        request.body = body;
        request
    }

    pub(crate) fn send(&self, method: &str, path: &str, body: Vec<u8>) -> Result<Reply, Failure> {
        self.client
            .send(&self.target, self.outgoing(method, path, body))
            .map_err(|_| no_answer())
    }

    /// A change, sent under a number of its own: when the connection is lost it is sent once
    /// more under the same number, and the kernel does the work once.
    pub(crate) fn command(
        &self,
        method: &str,
        path: &str,
        body: Vec<u8>,
    ) -> Result<Reply, Failure> {
        let mut bytes = [0_u8; 16];
        getrandom::fill(&mut bytes)
            .map_err(|_| Failure::from("the request could not be numbered".to_string()))?;
        let key = format!("{:032x}", u128::from_ne_bytes(bytes));
        let numbered = || {
            let mut request = self.outgoing(method, path, body.clone());
            request.headers.add("idempotency-key", key.clone());
            request
        };
        self.client
            .send(&self.target, numbered())
            .or_else(|_| self.client.send(&self.target, numbered()))
            .map_err(|_| no_answer())
    }

    pub(crate) fn open(&self, path: &str) -> Result<StreamReply, Failure> {
        self.client
            .open(&self.target, self.outgoing("GET", path, Vec::new()))
            .map_err(|_| not_running())
    }

    /// The answer of a read, for a command that needs it before it can ask for a change.
    pub(crate) fn read(&self, path: &str) -> Result<serde_json::Value, Failure> {
        let reply = self.send("GET", path, Vec::new())?;
        if reply.status != 200 {
            return Err(refusal(reply.status, &reply.body));
        }
        serde_json::from_slice(&reply.body)
            .map_err(|_| Failure::from("the answer could not be read".to_string()))
    }
}

/// A refusal of the kernel in its own sentence, with each problem against its key.
pub(crate) fn refusal(status: u16, body: &[u8]) -> Failure {
    let body: serde_json::Value = serde_json::from_slice(body).unwrap_or_default();
    let mut message = body["message"]
        .as_str()
        .unwrap_or("That did not work.")
        .to_string();
    for problem in body["problems"].as_array().into_iter().flatten() {
        let part = |name: &str| problem[name].as_str().unwrap_or("").to_string();
        message.push_str(&format!("\n  {}: {}", part("key"), part("message")));
    }
    Failure {
        code: if status >= 500 {
            crate::failure::BROKE
        } else {
            crate::failure::FAILED
        },
        message,
    }
}
