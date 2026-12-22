//! A kernel of our own: it plays the runner protocol over a unix socket, keeps what it is
//! told, refuses a late report, and can go away and come back.

use crate::lock;
use domain::command::{Assignment, Report};
use domain::types::AttemptId;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use wire::{Limits, Listen, Request, Response, Server};

pub(crate) const TOKEN: &str = "canary-runner-token";

/// A report that was taken: the attempt, the facts, the files by name.
pub(crate) type Taken = (AttemptId, Report, Vec<(String, Vec<u8>)>);

#[derive(Default)]
pub(crate) struct Record {
    pub queue: VecDeque<Assignment>,
    /// Answers already given to a claim key.
    claims: BTreeMap<String, Value>,
    /// Claimed and not ended.
    pub live: BTreeSet<AttemptId>,
    /// Attempts the kernel cancels.
    pub cancel: BTreeSet<AttemptId>,
    /// Kept up to the last whole line; the rest is lost when the kernel goes away.
    pub logs: BTreeMap<AttemptId, Vec<u8>>,
    pending: BTreeMap<AttemptId, Vec<u8>>,
    pub blobs: BTreeMap<String, Vec<u8>>,
    pub reports: Vec<Taken>,
    pub refused: Vec<AttemptId>,
    pub heartbeats: Vec<Value>,
    /// Take the next report, then fail to say so.
    pub lose_answer: bool,
    /// Give each assignment out twice.
    pub twice: bool,
    pub registered: u32,
    /// The kernel no longer knows the worker until it registers again.
    pub forgot: bool,
}

pub(crate) struct Kernel {
    server: Option<Server>,
    pub socket: PathBuf,
    pub record: Arc<Mutex<Record>>,
}

fn answer(status: u16, body: &Value) -> Response {
    Response::bytes(status, "application/json", body.to_string().into_bytes())
}

fn attempt(text: &Value) -> AttemptId {
    AttemptId::parse(text.as_str().unwrap()).unwrap()
}

impl Record {
    pub fn log_of(&self, id: AttemptId) -> Vec<u8> {
        let mut all = self.logs.get(&id).cloned().unwrap_or_default();
        all.extend(self.pending.get(&id).cloned().unwrap_or_default());
        all
    }

    fn append(&mut self, id: AttemptId, offset: usize, bytes: &[u8]) -> usize {
        let kept = self.logs.entry(id).or_default();
        let pending = self.pending.entry(id).or_default();
        let have = kept.len() + pending.len();
        if offset <= have
            && let Some(new) = bytes.get(have - offset..)
        {
            pending.extend_from_slice(new);
            if let Some(end) = pending.iter().rposition(|b| *b == b'\n') {
                kept.extend(pending.drain(..=end));
            }
        }
        kept.len() + pending.len()
    }

    fn claim(&mut self, key: &str) -> Value {
        if let Some(given) = self.claims.get(key) {
            return given.clone();
        }
        let Some(one) = self.queue.pop_front() else {
            return json!({ "assignments": [] });
        };
        self.live.insert(one.attempt);
        if self.twice {
            self.queue.push_front(one.clone());
            self.twice = false;
        }
        let given = json!({ "assignments": [one] });
        self.claims.insert(key.to_string(), given.clone());
        given
    }

    fn heartbeat(&mut self, body: Value) -> Value {
        let mut cancel = Vec::new();
        let mut unwanted = Vec::new();
        for one in body["running"].as_array().unwrap() {
            let id = attempt(one);
            if self.cancel.contains(&id) {
                cancel.push(json!({ "attempt": id.to_string() }));
            } else if !self.live.contains(&id) {
                unwanted.push(json!({ "attempt": id.to_string() }));
            }
        }
        self.heartbeats.push(body);
        json!({ "cancel": cancel, "unwanted": unwanted })
    }

    fn report(&mut self, body: &Value) -> Response {
        let id = attempt(&body["attempt"]);
        if !self.live.remove(&id) {
            self.refused.push(id);
            return answer(
                200,
                &json!({ "accepted": false, "code": "attempt_finished" }),
            );
        }
        let Ok(report) = serde_json::from_value::<Report>(body["report"].clone()) else {
            return answer(400, &json!({ "message": "unreadable" }));
        };
        let files = body["files"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| {
                let blob = &self.blobs[f["blob"].as_str().unwrap()];
                (f["name"].as_str().unwrap().to_string(), blob.clone())
            })
            .collect();
        self.reports.push((id, report, files));
        if std::mem::take(&mut self.lose_answer) {
            return answer(503, &json!({ "message": "gone" }));
        }
        answer(200, &json!({ "accepted": true }))
    }
}

fn handle(record: &Mutex<Record>, request: &Request) -> Response {
    let bearer = format!("Bearer {TOKEN}");
    if request.headers.get("authorization") != Some(bearer.as_str()) {
        return answer(401, &json!({ "message": "no" }));
    }
    let body = || serde_json::from_slice::<Value>(&request.body).unwrap();
    let mut record = lock(record);
    let path = request.path.strip_prefix("/runner/v1/").unwrap_or_default();
    match (request.method.as_str(), path) {
        ("POST", "register") => {
            record.registered += 1;
            record.forgot = false;
            answer(200, &json!({ "runner": "worker-1" }))
        }
        ("POST", "claim") if record.forgot => answer(403, &json!({ "message": "who" })),
        ("POST", "claim") => {
            let key = request.headers.get("idempotency-key").unwrap();
            let given = record.claim(key);
            answer(200, &given)
        }
        // The real kernel takes no more than this in one call.
        ("POST", "heartbeat") if body()["running"].as_array().unwrap().len() > 256 => {
            answer(413, &json!({ "message": "too much" }))
        }
        ("POST", "heartbeat") => {
            let given = record.heartbeat(body());
            answer(200, &given)
        }
        ("POST", "log") => {
            let query: BTreeMap<&str, &str> = request
                .query
                .split('&')
                .filter_map(|p| p.split_once('='))
                .collect();
            let id = AttemptId::parse(query["attempt"]).unwrap();
            if !record.live.contains(&id) {
                return answer(409, &json!({ "message": "ended" }));
            }
            let offset = query["offset"].parse().unwrap();
            let stored = record.append(id, offset, &request.body);
            answer(200, &json!({ "stored": stored }))
        }
        ("PUT", "blob") => {
            let hash = format!("{:064x}", record.blobs.len() + 1);
            record.blobs.insert(hash.clone(), request.body.clone());
            answer(200, &json!({ "hash": hash }))
        }
        ("GET", path) => match path.strip_prefix("blob/").and_then(|h| record.blobs.get(h)) {
            Some(bytes) => Response::bytes(200, "application/octet-stream", bytes.clone()),
            None => answer(404, &json!({ "message": "none" })),
        },
        ("POST", "report") => record.report(&body()),
        _ => answer(404, &json!({ "message": "none" })),
    }
}

impl Kernel {
    pub fn new(folder: &Path) -> Kernel {
        let mut kernel = Kernel {
            server: None,
            socket: folder.join("kernel.sock"),
            record: Arc::default(),
        };
        kernel.come_back();
        kernel
    }

    pub fn go_away(&mut self) {
        drop(self.server.take());
        let _ = std::fs::remove_file(&self.socket);
        lock(&self.record).pending.clear();
    }

    pub fn come_back(&mut self) {
        let record = Arc::clone(&self.record);
        let limits = Limits {
            workers: 64,
            ..Limits::default()
        };
        self.server = Some(
            wire::serve(
                Listen::Unix(self.socket.clone()),
                limits,
                Arc::new(move |request: Request| handle(&record, &request)),
            )
            .unwrap(),
        );
    }
}
