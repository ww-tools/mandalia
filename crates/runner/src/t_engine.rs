//! A container engine of our own on a unix socket. A "container" is a process on this
//! computer: the paths inside it are changed into the folders that were mounted.

use crate::lock;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::io::Read;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;
use wire::{Limits, Listen, Request, Response, Server};

#[derive(Clone, Debug, Default)]
pub(crate) struct Box_ {
    pub labels: BTreeMap<String, String>,
    pub image: String,
    pub network: String,
    pub command: Vec<String>,
    env: Vec<String>,
    folder: String,
    /// (inside, on this computer, read only)
    pub mounts: Vec<(String, String, bool)>,
    pid: u32,
    pub running: bool,
    code: i64,
    output: Vec<(u8, Vec<u8>)>,
}

#[derive(Default)]
pub(crate) struct Boxes {
    /// Every container ever made, removed ones too.
    pub made: BTreeMap<String, Box_>,
    pub present: Vec<String>,
    pub killed: Vec<String>,
    pub removed: Vec<String>,
}

pub(crate) struct Engine {
    server: Option<Server>,
    pub socket: PathBuf,
    pub boxes: Arc<Mutex<Boxes>>,
}

impl Drop for Engine {
    fn drop(&mut self) {
        let running: Vec<u32> = lock(&self.boxes)
            .made
            .values()
            .filter(|b| b.running)
            .map(|b| b.pid)
            .collect();
        running.into_iter().for_each(stop);
        drop(self.server.take());
    }
}

fn stop(pid: u32) {
    if pid != 0 {
        // The whole group: a shell and what it started.
        let _ = Command::new("sh")
            .args(["-c", &format!("kill -s KILL -- -{pid} 2>/dev/null")])
            .status();
    }
}

/// Puts the mounted folders in the place of the paths inside the container.
fn outside(text: &str, mounts: &[(String, String, bool)]) -> String {
    let mut out = String::new();
    let mut rest = text;
    'next: while !rest.is_empty() {
        let starts = out
            .chars()
            .next_back()
            .is_none_or(|c| " '\"=(\n".contains(c));
        if starts && rest.starts_with('/') {
            for (inside, host, _) in mounts {
                if let Some(after) = rest.strip_prefix(inside.as_str())
                    && after.chars().next().is_none_or(|c| "/ '\")\n;".contains(c))
                {
                    out.push_str(host);
                    rest = after;
                    continue 'next;
                }
            }
        }
        let mut chars = rest.chars();
        out.extend(chars.next());
        rest = chars.as_str();
    }
    out
}

fn answer(status: u16, body: &Value) -> Response {
    Response::bytes(status, "application/json", body.to_string().into_bytes())
}

fn create(boxes: &Mutex<Boxes>, request: &Request) -> Response {
    let body: Value = serde_json::from_slice(&request.body).unwrap();
    let texts = |v: &Value| -> Vec<String> {
        v.as_array()
            .unwrap()
            .iter()
            .map(|s| s.as_str().unwrap().to_string())
            .collect()
    };
    let mounts = body["HostConfig"]["Mounts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| {
            (
                m["Target"].as_str().unwrap().to_string(),
                m["Source"].as_str().unwrap().to_string(),
                m["ReadOnly"].as_bool().unwrap(),
            )
        })
        .collect();
    let mut command = texts(&body["Entrypoint"]);
    command.extend(texts(&body["Cmd"]));
    let made = Box_ {
        labels: serde_json::from_value(body["Labels"].clone()).unwrap(),
        image: body["Image"].as_str().unwrap().to_string(),
        network: body["HostConfig"]["NetworkMode"].as_str().unwrap().into(),
        command,
        env: texts(&body["Env"]),
        folder: body["WorkingDir"].as_str().unwrap().to_string(),
        mounts,
        ..Box_::default()
    };
    let mut boxes = lock(boxes);
    let id = format!("{:064x}", boxes.made.len() + 1);
    boxes.made.insert(id.clone(), made);
    boxes.present.push(id.clone());
    answer(201, &json!({ "Id": id }))
}

fn pump(
    boxes: &Arc<Mutex<Boxes>>,
    id: &str,
    stream: u8,
    mut from: impl Read + Send + 'static,
) -> thread::JoinHandle<()> {
    let (boxes, id) = (Arc::clone(boxes), id.to_string());
    thread::spawn(move || {
        let mut piece = [0_u8; 4096];
        while let Ok(n) = from.read(&mut piece) {
            if n == 0 {
                break;
            }
            if let Some(one) = lock(&boxes).made.get_mut(&id) {
                one.output.push((stream, piece[..n].to_vec()));
            }
        }
    })
}

fn start(boxes: &Arc<Mutex<Boxes>>, id: &str) -> Response {
    let one = lock(boxes).made[id].clone();
    let line: Vec<String> = one
        .command
        .iter()
        .map(|c| outside(c, &one.mounts))
        .collect();
    let mut command = Command::new(&line[0]);
    command
        .args(&line[1..])
        .current_dir(outside(&one.folder, &one.mounts))
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0);
    for pair in &one.env {
        let (name, value) = pair.split_once('=').unwrap();
        command.env(name, outside(value, &one.mounts));
    }
    let mut child = command.spawn().unwrap();
    let out = child.stdout.take().unwrap();
    let err = child.stderr.take().unwrap();
    let pumps = [pump(boxes, id, 1, out), pump(boxes, id, 2, err)];
    if let Some(one) = lock(boxes).made.get_mut(id) {
        one.pid = child.id();
        one.running = true;
    }
    let (boxes, id) = (Arc::clone(boxes), id.to_string());
    thread::spawn(move || {
        let status = child.wait().unwrap();
        // The last of the output is read before the end is told, as an engine does it. A
        // grandchild that keeps a pipe open is not waited for past a few seconds.
        let until = std::time::Instant::now() + Duration::from_secs(5);
        while !pumps.iter().all(thread::JoinHandle::is_finished)
            && std::time::Instant::now() < until
        {
            thread::sleep(Duration::from_millis(2));
        }
        let code = status
            .code()
            .map_or_else(|| 128 + i64::from(status.signal().unwrap_or(0)), i64::from);
        if let Some(one) = lock(&boxes).made.get_mut(&id) {
            one.running = false;
            one.code = code;
        }
    });
    Response::bytes(204, "text/plain", Vec::new())
}

fn logs(boxes: &Arc<Mutex<Boxes>>, id: &str) -> Response {
    let (send, pieces) = mpsc::channel();
    let (boxes, id) = (Arc::clone(boxes), id.to_string());
    thread::spawn(move || {
        let mut at = 0;
        loop {
            let (new, running) = {
                let boxes = lock(&boxes);
                let one = &boxes.made[&id];
                (one.output[at..].to_vec(), one.running)
            };
            at += new.len();
            for (stream, bytes) in &new {
                let mut frame = vec![*stream, 0, 0, 0];
                frame.extend(u32::try_from(bytes.len()).unwrap().to_be_bytes());
                frame.extend(bytes);
                if send.send(frame).is_err() {
                    return;
                }
            }
            if !running && new.is_empty() {
                return;
            }
            thread::sleep(Duration::from_millis(10));
        }
    });
    Response::stream(200, "application/vnd.docker.raw-stream", pieces)
}

fn kill(boxes: &Mutex<Boxes>, id: &str) -> Response {
    let pid = {
        let mut boxes = lock(boxes);
        let running = boxes.made.get(id).filter(|b| b.running).map(|b| b.pid);
        if running.is_some() {
            boxes.killed.push(id.to_string());
        }
        running
    };
    match pid {
        Some(pid) => {
            stop(pid);
            Response::bytes(204, "text/plain", Vec::new())
        }
        None => answer(409, &json!({ "message": "not running" })),
    }
}

fn decoded(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] == b'%' {
            out.push(u8::from_str_radix(&text[at + 1..at + 3], 16).unwrap());
            at += 3;
        } else {
            out.push(bytes[at]);
            at += 1;
        }
    }
    String::from_utf8(out).unwrap()
}

fn listing(boxes: &Mutex<Boxes>, query: &str) -> Response {
    let filters = query.split("filters=").nth(1).unwrap_or("%7B%7D");
    let filters: Value = serde_json::from_str(&decoded(filters)).unwrap();
    let wanted: Vec<(String, String)> = filters["label"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| {
            let (k, v) = l.as_str().unwrap().split_once('=').unwrap();
            (k.to_string(), v.to_string())
        })
        .collect();
    let boxes = lock(boxes);
    let found: Vec<Value> = boxes
        .present
        .iter()
        .filter(|id| {
            wanted
                .iter()
                .all(|(k, v)| boxes.made[*id].labels.get(k) == Some(v))
        })
        .map(|id| {
            let one = &boxes.made[id];
            let state = if one.running { "running" } else { "exited" };
            json!({ "Id": id, "State": state, "Labels": one.labels })
        })
        .collect();
    answer(200, &Value::Array(found))
}

fn handle(boxes: &Arc<Mutex<Boxes>>, request: &Request) -> Response {
    let parts: Vec<&str> = request.path.split('/').filter(|p| !p.is_empty()).collect();
    let method = request.method.as_str();
    let gone = || answer(404, &json!({ "message": "no such container" }));
    let present = |id: &str| lock(boxes).present.iter().any(|p| p == id);
    match (method, parts.as_slice()) {
        ("GET", ["version"]) => answer(200, &json!({ "ApiVersion": "1.45" })),
        ("POST", [_, "containers", "create"]) => create(boxes, request),
        ("GET", [_, "containers", "json"]) => listing(boxes, &request.query),
        (_, [_, "containers", id, ..]) if !present(id) => gone(),
        ("POST", [_, "containers", id, "start"]) => start(boxes, id),
        ("POST", [_, "containers", id, "kill"]) => kill(boxes, id),
        ("GET", [_, "containers", id, "logs"]) => logs(boxes, id),
        ("POST", [_, "containers", id, "wait"]) => {
            while lock(boxes).made[*id].running {
                thread::sleep(Duration::from_millis(10));
            }
            answer(200, &json!({ "StatusCode": lock(boxes).made[*id].code }))
        }
        ("GET", [_, "containers", id, "json"]) => {
            let one = lock(boxes).made[*id].clone();
            answer(
                200,
                &json!({ "Id": id, "Image": one.image, "Config": { "Labels": one.labels },
                    "State": { "Status": "exited", "Running": one.running,
                               "OOMKilled": false, "ExitCode": one.code } }),
            )
        }
        ("DELETE", [_, "containers", id]) => {
            let _ = kill_quietly(boxes, id);
            let mut boxes = lock(boxes);
            boxes.present.retain(|p| p != id);
            boxes.removed.push((*id).to_string());
            Response::bytes(204, "text/plain", Vec::new())
        }
        _ => answer(404, &json!({ "message": "page not found" })),
    }
}

/// Removing a running container stops it; that is not counted as a kill.
fn kill_quietly(boxes: &Mutex<Boxes>, id: &str) -> Option<()> {
    let pid = lock(boxes).made.get(id).filter(|b| b.running)?.pid;
    stop(pid);
    while lock(boxes).made[id].running {
        thread::sleep(Duration::from_millis(10));
    }
    Some(())
}

pub(crate) fn serve(folder: &Path) -> Engine {
    let socket = folder.join("engine.sock");
    let boxes: Arc<Mutex<Boxes>> = Arc::default();
    let shared = Arc::clone(&boxes);
    let limits = Limits {
        workers: 128,
        ..Limits::default()
    };
    let server = wire::serve(
        Listen::Unix(socket.clone()),
        limits,
        Arc::new(move |request: Request| handle(&shared, &request)),
    )
    .unwrap();
    Engine {
        server: Some(server),
        socket,
        boxes,
    }
}

/// Something other than the runner ends every running container.
pub(crate) fn end_from_outside(engine: &Engine) {
    let running: Vec<u32> = lock(&engine.boxes)
        .made
        .values()
        .filter(|b| b.running)
        .map(|b| b.pid)
        .collect();
    running.into_iter().for_each(stop);
}

/// A container somebody else left: with these labels, never started.
pub(crate) fn leave(engine: &Engine, labels: &[(&str, &str)]) -> String {
    let mut boxes = lock(&engine.boxes);
    let id = format!("{:064x}", boxes.made.len() + 1);
    let one = Box_ {
        labels: labels
            .iter()
            .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
            .collect(),
        ..Box_::default()
    };
    boxes.made.insert(id.clone(), one);
    boxes.present.push(id.clone());
    id
}

#[test]
fn paths_inside_become_folders_outside() {
    let mounts = vec![("/out".into(), "/t/io/out".into(), false)];
    assert_eq!(
        outside("> '/out/r' /outer /x/out \"/out\"", &mounts),
        "> '/t/io/out/r' /outer /x/out \"/t/io/out\""
    );
}
