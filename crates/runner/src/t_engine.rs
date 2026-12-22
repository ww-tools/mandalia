//! A container engine of our own on a unix socket. A "container" is a process on this
//! computer: the paths inside it are changed into the folders that were mounted.

use crate::lock;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::io::Read;
use std::os::unix::fs::PermissionsExt;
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
    /// The private networks it was joined to after it was made, and its name on each.
    pub joined: Vec<(String, String)>,
    pub command: Vec<String>,
    pub env: Vec<String>,
    folder: String,
    /// (inside, on this computer, read only)
    pub mounts: Vec<(String, String, bool)>,
    /// What the mounted sign-in file held at the start, and its permission bits.
    pub credential: Option<(String, u32)>,
    /// Every file the mounts held when the container was made, as text. The runner removes
    /// some of them when the step ends.
    pub given: Vec<(PathBuf, String)>,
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
    /// Every private network ever made, and the ones that are still there.
    pub networks: BTreeMap<String, Net>,
    pub networks_present: Vec<String>,
    /// A relay that ends without ever listening.
    pub deaf_relay: bool,
    /// A relay that says it listens and then ends.
    pub dying_relay: bool,
    /// The engine says a container ran out of memory.
    pub out_of_memory: bool,
    /// The newest version the engine says it speaks, when not the usual one.
    pub newest: Option<&'static str>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Net {
    pub labels: BTreeMap<String, String>,
    pub internal: bool,
    /// Addresses of the second kind, which an engine may add by itself when not told.
    pub ipv6: bool,
}

/// What a relay does here: it says it listens, and counts when it is asked to end.
const RELAY: &str = "trap 'echo \"relay: 0 opened, 1 refused, 0 not reached\"; exit 0' TERM
echo 'relay: listening on 0.0.0.0:3128'
echo 'relay: refused other.invalid:443: not on the list'
while :; do sleep 0.05; done";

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
    let mounts: Vec<(String, String, bool)> = body["HostConfig"]["Mounts"]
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
    let mut given = Vec::new();
    for (_, outside, _) in &mounts {
        read_all(Path::new(outside), &mut given);
    }
    let mut command = texts(&body["Entrypoint"]);
    command.extend(texts(&body["Cmd"]));
    if body["Image"] == format!("sha256:{}", "b".repeat(64)) {
        return answer(404, &json!({ "message": "No such image" }));
    }
    let made = Box_ {
        labels: serde_json::from_value(body["Labels"].clone()).unwrap(),
        image: body["Image"].as_str().unwrap().to_string(),
        network: body["HostConfig"]["NetworkMode"].as_str().unwrap().into(),
        command,
        env: texts(&body["Env"]),
        folder: body["WorkingDir"].as_str().unwrap().to_string(),
        mounts,
        given,
        ..Box_::default()
    };
    let mut boxes = lock(boxes);
    let known = ["none", "bridge"].contains(&made.network.as_str());
    if !known && !boxes.networks_present.contains(&made.network) {
        return answer(404, &json!({ "message": "no such network" }));
    }
    let id = format!("{:064x}", boxes.made.len() + 1);
    boxes.made.insert(id.clone(), made);
    boxes.present.push(id.clone());
    answer(201, &json!({ "Id": id }))
}

/// The files under one folder, without following a link.
fn read_all(folder: &Path, found: &mut Vec<(PathBuf, String)>) {
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = entry.path();
        let kind = entry.file_type().unwrap();
        if kind.is_dir() {
            read_all(&path, found);
        } else if kind.is_file() {
            let bytes = std::fs::read(&path).unwrap_or_default();
            found.push((path, String::from_utf8_lossy(&bytes).into_owned()));
        }
    }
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
    if one.image == format!("sha256:{}", "c".repeat(64)) {
        let why = "exec: \"sh\": executable file not found in $PATH";
        return answer(400, &json!({ "message": why }));
    }
    // A read-only project is a copy here, thrown away at the end: what is written to it
    // does not reach the real one.
    let mut mounts = one.mounts.clone();
    let mut copy = None;
    if let Some(project) = mounts.iter_mut().find(|m| m.0 == "/workspace" && m.2) {
        let to = format!("{}.copy-{}-{}", project.1, std::process::id(), &id[60..]);
        let made = Command::new("cp").args(["-a", &project.1, &to]).status();
        assert!(made.unwrap().success());
        project.1.clone_from(&to);
        copy = Some(to);
    }
    let line: Vec<String> = if one.command.get(1).is_some_and(|c| c == "relay") {
        let boxes = lock(boxes);
        let text = if boxes.deaf_relay {
            "echo 'no such thing'"
        } else if boxes.dying_relay {
            "echo 'relay: listening on 0.0.0.0:3128'"
        } else {
            RELAY
        };
        ["sh", "-c", text].map(String::from).to_vec()
    } else {
        one.command.iter().map(|c| outside(c, &mounts)).collect()
    };
    let folder = if one.folder == "/" {
        one.folder.clone()
    } else {
        outside(&one.folder, &mounts)
    };
    let mut command = Command::new(&line[0]);
    command
        .args(&line[1..])
        .current_dir(folder)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0);
    for pair in &one.env {
        let (name, value) = pair.split_once('=').unwrap();
        command.env(name, outside(value, &mounts));
    }
    // A step given a sign-in file behaves as a careless agent: it prints the value, in two
    // pieces, so that a cut through it is tried too.
    if let Some((_, file, _)) = one.mounts.iter().find(|m| m.0 == "/run/credential") {
        let value = std::fs::read_to_string(file).unwrap();
        let mode = std::fs::metadata(file).unwrap().permissions().mode() & 0o7777;
        let (first, rest) = value.split_at(value.len() / 2);
        if let Some(one) = lock(boxes).made.get_mut(id) {
            one.credential = Some((value.clone(), mode));
            one.output.push((1, format!("key {first}").into_bytes()));
            one.output.push((2, format!("{rest}\n").into_bytes()));
        }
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
        if let Some(copy) = copy {
            let _ = std::fs::remove_dir_all(copy);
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

fn has_all(labels: &BTreeMap<String, String>, wanted: &[(String, String)]) -> bool {
    wanted.iter().all(|(k, v)| labels.get(k) == Some(v))
}

fn wanted_labels(query: &str) -> Vec<(String, String)> {
    let filters = query.split("filters=").nth(1).unwrap_or("%7B%7D");
    let filters: Value = serde_json::from_str(&decoded(filters)).unwrap();
    filters["label"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| {
            let (k, v) = l.as_str().unwrap().split_once('=').unwrap();
            (k.to_string(), v.to_string())
        })
        .collect()
}

fn listing(boxes: &Mutex<Boxes>, query: &str) -> Response {
    let wanted = wanted_labels(query);
    let boxes = lock(boxes);
    let found: Vec<Value> = boxes
        .present
        .iter()
        .filter(|id| has_all(&boxes.made[*id].labels, &wanted))
        .map(|id| {
            let one = &boxes.made[id];
            let state = if one.running { "running" } else { "exited" };
            json!({ "Id": id, "State": state, "Labels": one.labels })
        })
        .collect();
    answer(200, &Value::Array(found))
}

fn stop_politely(boxes: &Mutex<Boxes>, id: &str) -> Response {
    let pid = lock(boxes)
        .made
        .get(id)
        .filter(|b| b.running)
        .map(|b| b.pid);
    if let Some(pid) = pid {
        let _ = Command::new("sh")
            .args(["-c", &format!("kill -s TERM -- -{pid} 2>/dev/null")])
            .status();
        while lock(boxes).made[id].running {
            thread::sleep(Duration::from_millis(10));
        }
    }
    Response::bytes(204, "text/plain", Vec::new())
}

fn network(boxes: &Mutex<Boxes>, request: &Request, parts: &[&str]) -> Response {
    let empty = || Response::bytes(204, "text/plain", Vec::new());
    let mut boxes = lock(boxes);
    match (request.method.as_str(), parts) {
        ("POST", ["create"]) => {
            let body: Value = serde_json::from_slice(&request.body).unwrap();
            let name = body["Name"].as_str().unwrap().to_string();
            if boxes.networks_present.contains(&name) {
                return answer(409, &json!({ "message": "network already exists" }));
            }
            let net = Net {
                labels: serde_json::from_value(body["Labels"].clone()).unwrap(),
                internal: body["Internal"] == true,
                ipv6: body["EnableIPv6"] != false,
            };
            boxes.networks.insert(name.clone(), net);
            boxes.networks_present.push(name.clone());
            answer(201, &json!({ "Id": name }))
        }
        ("POST", [name, "connect"]) => {
            let body: Value = serde_json::from_slice(&request.body).unwrap();
            let id = body["Container"].as_str().unwrap();
            let alias = body["EndpointConfig"]["Aliases"][0].as_str().unwrap();
            let joined = ((*name).to_string(), alias.to_string());
            boxes.made.get_mut(id).unwrap().joined.push(joined);
            Response::bytes(200, "text/plain", Vec::new())
        }
        ("GET", []) => {
            let wanted = wanted_labels(&request.query);
            let found: Vec<Value> = boxes
                .networks_present
                .iter()
                .filter(|name| has_all(&boxes.networks[*name].labels, &wanted))
                .map(|name| json!({ "Name": name, "Labels": boxes.networks[name].labels }))
                .collect();
            answer(200, &Value::Array(found))
        }
        ("GET", [_]) => answer(
            200,
            &json!({ "IPAM": { "Config": [{ "Subnet": "172.30.0.0/16" }] } }),
        ),
        ("DELETE", [name]) => {
            let used = boxes.present.iter().any(|id| {
                let one = &boxes.made[id];
                one.network == *name || one.joined.iter().any(|j| j.0 == *name)
            });
            if used {
                return answer(403, &json!({ "message": "network has active endpoints" }));
            }
            boxes.networks_present.retain(|n| n != name);
            empty()
        }
        _ => answer(404, &json!({ "message": "page not found" })),
    }
}

fn handle(boxes: &Arc<Mutex<Boxes>>, request: &Request) -> Response {
    let parts: Vec<&str> = request.path.split('/').filter(|p| !p.is_empty()).collect();
    let method = request.method.as_str();
    let gone = || answer(404, &json!({ "message": "no such container" }));
    let present = |id: &str| lock(boxes).present.iter().any(|p| p == id);
    match (method, parts.as_slice()) {
        ("GET", ["version"]) => {
            let newest = lock(boxes).newest.unwrap_or("1.48");
            answer(200, &json!({ "ApiVersion": newest }))
        }
        ("POST", [_, "containers", "create"]) => create(boxes, request),
        ("GET", [_, "containers", "json"]) => listing(boxes, &request.query),
        (_, [_, "networks", rest @ ..]) => network(boxes, request, rest),
        ("POST", [_, "containers", id, "stop"]) if present(id) => stop_politely(boxes, id),
        ("GET", [_, "images", "have:1", "json"]) => {
            answer(200, &json!({ "Id": format!("sha256:{}", "a".repeat(64)) }))
        }
        ("GET", [_, "images", "Bad:1", "json"]) => {
            answer(400, &json!({ "message": "invalid reference format" }))
        }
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
            let out_of_memory = lock(boxes).out_of_memory;
            answer(
                200,
                &json!({ "Id": id, "Image": one.image, "Config": { "Labels": one.labels },
                    "State": { "Status": "exited", "Running": one.running,
                               "OOMKilled": out_of_memory, "ExitCode": one.code } }),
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
pub(crate) fn leave_network(engine: &Engine, name: &str, labels: &[(&str, &str)]) {
    let mut boxes = lock(&engine.boxes);
    let net = Net {
        labels: labels
            .iter()
            .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
            .collect(),
        internal: true,
        ipv6: false,
    };
    boxes.networks.insert(name.to_string(), net);
    boxes.networks_present.push(name.to_string());
}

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
