//! The client against a small engine of our own on a unix socket.

use super::*;
use crate::testutil::Temp;
use domain::types::Network;
use proptest::prelude::*;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, mpsc};
use std::time::Instant;
use wire::{Limits, Listen, Request, Response, Server};

const ID: &str = "4e3b1f8a9c2d5e6f7a8b9c0d1e2f3a4b5c6d7e8f9a0b1c2d3e4f5a6b7c8d9e0f";
const IMAGE: &str = "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const VERSION: &str = include_str!("../../fixtures/engine/version.json");
const CALL: Duration = Duration::from_secs(20);

type Seen = Arc<Mutex<Vec<(String, String, Vec<u8>)>>>;

struct Fake {
    _server: Server,
    socket: PathBuf,
    seen: Seen,
    _temp: Temp,
}

fn answer(status: u16, body: &str) -> Response {
    Response::bytes(status, "application/json", body.as_bytes().to_vec())
}

/// An engine that answers `/version` with `version` and everything else with `handler`.
fn fake(
    version: &'static str,
    handler: impl Fn(&Request) -> Response + Send + Sync + 'static,
) -> Fake {
    let temp = Temp::new();
    let socket = temp.path().join("engine.sock");
    let seen: Seen = Arc::default();
    let log = Arc::clone(&seen);
    let serve = move |request: Request| {
        let method = request.method.as_str().to_string();
        let path = match request.query.as_str() {
            "" => request.path.clone(),
            query => format!("{}?{query}", request.path),
        };
        log.lock()
            .unwrap()
            .push((method, path, request.body.clone()));
        if request.path == "/version" {
            answer(200, version)
        } else {
            handler(&request)
        }
    };
    let server = wire::serve(
        Listen::Unix(socket.clone()),
        Limits::default(),
        Arc::new(serve),
    )
    .unwrap();
    Fake {
        _server: server,
        socket,
        seen,
        _temp: temp,
    }
}

fn connect_to(socket: &std::path::Path, call: Duration) -> Result<ContainerEngine, ContainerError> {
    ContainerEngine::connect(
        Target::Unix(socket.to_path_buf()),
        DataRoot::Volume("data".into()),
        "one",
        call,
    )
}

fn connect(fake: &Fake) -> ContainerEngine {
    connect_to(&fake.socket, CALL).unwrap()
}

fn spec() -> ContainerSpec {
    ContainerSpec {
        image: ImageId::parse(IMAGE).unwrap(),
        owner: Owner {
            attempt: AttemptId::new(7),
            ticket: Some(TicketId::parse("APP-1").unwrap()),
        },
        command: vec!["sh".into(), "-c".into(), "true".into()],
        env: vec![("A".into(), "1".into())],
        folder: "/workspace".into(),
        memory_bytes: 512 << 20,
        cpu_millis: 1500,
        network: Network::None,
        mounts: vec![
            Mount {
                from: SubPath::parse("work/my-site/APP-1").unwrap(),
                to: "/workspace".into(),
                read_only: false,
            },
            Mount {
                from: SubPath::parse("io/a-7/in").unwrap(),
                to: "/in".into(),
                read_only: true,
            },
        ],
    }
}

/// The good answers, from the fixtures.
fn good(request: &Request) -> Response {
    let path = request.path.as_str();
    let method = request.method.as_str();
    match path.rsplit('/').next().unwrap_or_default() {
        "create" => answer(201, include_str!("../../fixtures/engine/create.json")),
        "wait" => answer(200, include_str!("../../fixtures/engine/wait.json")),
        "json" if path.contains("/images/") => {
            answer(200, include_str!("../../fixtures/engine/image.json"))
        }
        "json" if path.ends_with("/containers/json") => {
            answer(200, include_str!("../../fixtures/engine/list.json"))
        }
        "json" => answer(200, include_str!("../../fixtures/engine/inspect.json")),
        "start" | "kill" => answer(204, ""),
        _ if method == "DELETE" => answer(204, ""),
        _ => answer(404, r#"{"message":"page not found"}"#),
    }
}

#[test]
fn each_call_has_the_shape_of_the_api() {
    let fake = fake(VERSION, good);
    let engine = connect(&fake);
    let image = engine
        .inspect_image(&ImageId::parse(IMAGE).unwrap())
        .unwrap();
    assert_eq!((image.id.as_str(), image.os.as_str()), (IMAGE, "linux"));
    let id = engine.create(&spec()).unwrap();
    assert_eq!(id.as_str(), ID);
    engine.start(&id).unwrap();
    let exit = engine.wait(&id, CALL).unwrap();
    assert_eq!(
        exit,
        Exit {
            code: 137,
            error: None
        }
    );
    let info = engine.inspect(&id).unwrap();
    assert!(info.out_of_memory && !info.running && info.exit_code == 137);
    let listed = engine.list(Some(AttemptId::new(7))).unwrap();
    assert_eq!(listed.len(), 2);
    assert_eq!(listed[0].attempt, Some(AttemptId::new(7)));
    assert_eq!(listed[1].attempt, None);
    engine.kill(&id).unwrap();
    engine.remove(&id).unwrap();

    let seen = fake.seen.lock().unwrap();
    let lines: Vec<String> = seen.iter().map(|(m, p, _)| format!("{m} {p}")).collect();
    let labels = [label("instance") + "=one", label("attempt") + "=a-7"];
    let filters = encoded(&serde_json::json!({ "label": labels }).to_string());
    assert_eq!(
        lines,
        [
            "GET /version".to_string(),
            format!("GET /v1.45/images/{IMAGE}/json"),
            "POST /v1.45/containers/create".to_string(),
            format!("POST /v1.45/containers/{ID}/start"),
            format!("POST /v1.45/containers/{ID}/wait?condition=not-running"),
            format!("GET /v1.45/containers/{ID}/json"),
            format!("GET /v1.45/containers/json?all=true&filters={filters}"),
            format!("POST /v1.45/containers/{ID}/kill"),
            format!("DELETE /v1.45/containers/{ID}?force=true&v=true"),
        ]
    );
    let sent: serde_json::Value = serde_json::from_slice(&seen[2].2).unwrap();
    let wanted: serde_json::Value =
        serde_json::from_str(include_str!("../../fixtures/engine/create-request.json")).unwrap();
    assert_eq!(sent, wanted);
}

#[test]
fn an_engine_that_is_too_old_or_too_new_is_refused_before_anything_else() {
    for version in [
        r#"{"ApiVersion":"1.44","MinAPIVersion":"1.24"}"#,
        r#"{"ApiVersion":"1.9"}"#,
        r#"{"ApiVersion":"2.3","MinAPIVersion":"2.0"}"#,
    ] {
        let fake = fake(version, good);
        let got = connect_to(&fake.socket, CALL).map(|_| ());
        let Err(error @ ContainerError::TooOld(_)) = got else {
            panic!("{version}: {got:?}");
        };
        let said = error.to_string();
        assert!(said.ends_with("update it and try again."), "{said}");
        assert_eq!(fake.seen.lock().unwrap().len(), 1);
    }
    let fake = fake("not json", good);
    let got = connect_to(&fake.socket, CALL).map(|_| ());
    assert!(matches!(got, Err(ContainerError::Unreadable(_))), "{got:?}");
}

#[test]
fn every_refusal_is_told_apart() {
    let status = Arc::new(Mutex::new(500));
    let answer_with = Arc::clone(&status);
    let fake = fake(VERSION, move |_| {
        answer(
            *answer_with.lock().unwrap(),
            include_str!("../../fixtures/engine/error.json"),
        )
    });
    let engine = connect(&fake);
    let id = ContainerId::parse(ID).unwrap();
    let image = ImageId::parse(IMAGE).unwrap();
    let all = |engine: &ContainerEngine| {
        vec![
            engine.inspect_image(&image).map(|_| ()),
            engine.create(&spec()).map(|_| ()),
            engine.start(&id),
            engine.wait(&id, CALL).map(|_| ()),
            engine.logs(&id, CALL).map(|_| ()),
            engine.kill(&id),
            engine.remove(&id),
            engine.inspect(&id).map(|_| ()),
            engine.list(None).map(|_| ()),
        ]
    };
    for got in all(&engine) {
        assert!(
            matches!(got, Err(ContainerError::Refused { status: 500, .. })),
            "{got:?}"
        );
    }
    *status.lock().unwrap() = 404;
    let answers = all(&engine);
    for (index, got) in answers.iter().enumerate() {
        // Stopping and removing what is not there has nothing left to do.
        if index == 5 || index == 6 {
            assert!(got.is_ok(), "{got:?}");
        } else {
            assert!(matches!(got, Err(ContainerError::Missing(_))), "{got:?}");
        }
    }
    *status.lock().unwrap() = 409;
    assert!(engine.kill(&id).is_ok(), "not running is stopped");
    assert!(engine.remove(&id).is_err());
    *status.lock().unwrap() = 304;
    assert!(engine.start(&id).is_ok(), "running already is started");
    *status.lock().unwrap() = 200;
    for got in [
        engine.wait(&id, CALL).map(|_| ()),
        engine.inspect(&id).map(|_| ()),
        engine.list(None).map(|_| ()),
    ] {
        assert!(matches!(got, Err(ContainerError::Unreadable(_))), "{got:?}");
    }
}

#[test]
fn an_engine_that_hangs_is_given_up_in_time() {
    let release = Arc::new(Mutex::new(()));
    let held = release.lock().unwrap();
    let wait_here = Arc::clone(&release);
    let fake = fake(VERSION, move |_| {
        drop(wait_here.lock());
        answer(204, "")
    });
    let engine = connect_to(&fake.socket, Duration::from_millis(400)).unwrap();
    let id = ContainerId::parse(ID).unwrap();
    let started = Instant::now();
    for got in [
        engine.start(&id),
        engine.kill(&id),
        engine.wait(&id, Duration::from_millis(400)).map(|_| ()),
        engine.logs(&id, CALL).map(|_| ()),
    ] {
        assert!(
            matches!(got, Err(ContainerError::Unreachable(_))),
            "{got:?}"
        );
    }
    assert!(started.elapsed() < Duration::from_secs(10));
    drop(held);
    let nobody = connect_to(&fake.socket.with_extension("none"), CALL).map(|_| ());
    assert!(matches!(nobody, Err(ContainerError::Unreachable(_))));
}

fn frame(stream: u8, data: &[u8]) -> Vec<u8> {
    let mut out = vec![stream, 0, 0, 0];
    out.extend(u32::try_from(data.len()).unwrap().to_be_bytes());
    out.extend_from_slice(data);
    out
}

fn streaming(chunks: Vec<Vec<u8>>) -> Fake {
    fake(VERSION, move |_| {
        let (tx, rx) = mpsc::channel();
        for chunk in chunks.clone() {
            tx.send(chunk).unwrap();
        }
        Response::stream(200, "application/vnd.docker.multiplexed-stream", rx)
    })
}

#[test]
fn the_log_arrives_in_pieces_and_ends() {
    let mut whole = frame(1, b"out\n");
    whole.extend(frame(2, b"err\n"));
    let (first, second) = whole.split_at(5);
    let fake = streaming(vec![first.to_vec(), second.to_vec()]);
    let engine = connect(&fake);
    let mut logs = engine.logs(&ContainerId::parse(ID).unwrap(), CALL).unwrap();
    let out = logs.next_piece().unwrap().unwrap();
    assert_eq!((out.from_errors, out.bytes), (false, b"out\n".to_vec()));
    let err = logs.next_piece().unwrap().unwrap();
    assert!(err.from_errors);
    assert_eq!(logs.next_piece().unwrap(), None);
}

#[test]
fn a_log_cut_in_the_middle_is_said_to_be_cut() {
    let whole = frame(1, b"a long line\n");
    let fake = streaming(vec![whole[..12].to_vec()]);
    let engine = connect(&fake);
    let mut logs = engine.logs(&ContainerId::parse(ID).unwrap(), CALL).unwrap();
    assert!(matches!(logs.next_piece(), Err(ContainerError::Cut(_))));
}

/// The connection itself breaks, which no well-behaved server can show.
#[test]
fn a_log_whose_connection_drops_is_said_to_be_cut() {
    let temp = Temp::new();
    let socket = temp.path().join("raw.sock");
    let listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
    let engine_side = std::thread::spawn(move || {
        let version = format!(
            "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{VERSION}",
            VERSION.len()
        );
        // A chunked answer that stops without its last chunk.
        let logs = "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3\r\n\x01\0\0\r\n";
        for reply in [version.as_str(), logs] {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = [0_u8; 4096];
            let _ = stream.read(&mut request).unwrap();
            stream.write_all(reply.as_bytes()).unwrap();
        }
    });
    let engine = connect_to(&socket, CALL).unwrap();
    let mut logs = engine.logs(&ContainerId::parse(ID).unwrap(), CALL).unwrap();
    let got = logs.next_piece();
    assert!(matches!(got, Err(ContainerError::Cut(_))), "{got:?}");
    engine_side.join().unwrap();
}

#[test]
fn what_is_not_allowed_never_reaches_the_engine() {
    let fake = fake(VERSION, good);
    let engine = connect(&fake);
    for name in ["node:26", "sha256:abc", "latest", ""] {
        assert!(ImageId::parse(name).is_err(), "{name}");
    }
    for path in ["", "/etc", "work/../..", "a//b", "a\\b", "c:x", "."] {
        assert!(SubPath::parse(path).is_err(), "{path}");
    }
    let mut cases = Vec::new();
    for change in 0..5 {
        let mut bad = spec();
        match change {
            0 => bad.command.clear(),
            1 => bad.memory_bytes = 0,
            2 => bad.cpu_millis = 0,
            3 => bad.env = vec![("A=B".into(), "1".into())],
            _ => bad.mounts[0].to = "/x/../etc".into(),
        }
        cases.push(bad);
    }
    for bad in cases {
        let got = engine.create(&bad);
        assert!(matches!(got, Err(ContainerError::NotAllowed(_))), "{got:?}");
    }
    assert_eq!(fake.seen.lock().unwrap().len(), 1);
}

#[test]
fn a_bind_mounted_data_root_mounts_folders_of_the_computer() {
    let mut open = spec();
    open.network = Network::Open;
    for (folder, source) in [
        ("/srv/data/", "/srv/data/work/my-site/APP-1"),
        ("C:\\data", "C:\\data/work/my-site/APP-1"),
    ] {
        let data = DataRoot::HostFolder(folder.into());
        data.check().unwrap();
        let body = open.request(&data, "one").unwrap();
        let sent: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(sent["HostConfig"]["Mounts"][0]["Source"], source);
        assert_eq!(sent["HostConfig"]["Mounts"][0]["Type"], "bind");
        assert_eq!(sent["HostConfig"]["NetworkMode"], "bridge");
    }
    for bad in [
        DataRoot::HostFolder("data".into()),
        DataRoot::Volume("a/b".into()),
        DataRoot::Volume(String::new()),
    ] {
        assert!(bad.check().is_err(), "{bad:?}");
    }
}

proptest! {
    #[test]
    fn fuzz_engine_answers(bytes in proptest::collection::vec(any::<u8>(), 0..300)) {
        let _ = check_version(&bytes);
        let _ = parse_list(&bytes);
        let _ = decode::<Waited>(&bytes, "x");
        let _ = decode::<Inspected>(&bytes, "x");
        let _ = decode::<Image>(&bytes, "x");
        let _ = decode::<Created>(&bytes, "x");
        let _ = refusal(500, &bytes);
    }

    #[test]
    fn fuzz_version_and_id_text(text in "\\PC{0,80}") {
        let _ = version(&text);
        if let Ok(id) = ContainerId::parse(&text) {
            prop_assert!(id.as_str().bytes().all(|b| b.is_ascii_hexdigit()));
        }
        prop_assert!(ImageId::parse(&text).is_err() || text.starts_with("sha256:"));
    }
}
