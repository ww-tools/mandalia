//! After `stop` and after the clients are dropped, no thread and no file handle of this process
//! is left behind. Runs in its own process (one test) so that nothing else is counting threads.
#![cfg(target_os = "linux")]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::Arc;
use std::sync::mpsc;
use std::time::{Duration, Instant};
use wire::{
    Body, Bound, Client, ClientLimits, Limits, Listen, Outgoing, Request, Response, Target,
    Upstream, serve,
};

fn count(dir: &str) -> usize {
    // A folder that cannot be read is not a folder with nothing left in it.
    std::fs::read_dir(dir)
        .and_then(|d| d.map(|e| e.map(|_| 1)).sum())
        .unwrap_or_else(|e| panic!("{dir}: {e}"))
}

fn settle(what: &str, base: usize, dir: &str) {
    let end = Instant::now() + Duration::from_secs(5);
    while count(dir) > base && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(
        count(dir) <= base,
        "{what}: {} left, {base} before",
        count(dir)
    );
}

#[test]
fn nothing_outlives_stop_and_the_dropped_clients() {
    let limits = Limits {
        read: Duration::from_millis(300),
        write: Duration::from_millis(500),
        idle: Duration::from_millis(600),
        ..Limits::default()
    };
    // Warm up once so that lazily started process-wide things are in the baseline.
    drop(Client::new(ClientLimits::default()).unwrap());
    std::thread::sleep(Duration::from_millis(300));
    let threads = count("/proc/self/task");
    let fds = count("/proc/self/fd");

    for round in 0..3 {
        let upstream = serve(
            Listen::Tcp("127.0.0.1:0".parse().unwrap()),
            limits.clone(),
            Arc::new(|_r: Request| Response::bytes(200, "text/plain", "up")),
        )
        .unwrap();
        let up_port = match upstream.address() {
            Bound::Tcp(a) => a.port(),
            #[cfg(unix)]
            Bound::Unix(_) => panic!("tcp expected"),
        };
        let (keep_tx, keep_rx) = mpsc::channel::<mpsc::Sender<Vec<u8>>>();
        let keep_tx = std::sync::Mutex::new(keep_tx);
        let front = serve(
            Listen::Tcp("127.0.0.1:0".parse().unwrap()),
            limits.clone(),
            Arc::new(move |r: Request| {
                if r.path == "/stream" {
                    let (tx, rx) = mpsc::channel::<Vec<u8>>();
                    let _ = tx.send(b"data: 1\n\n".to_vec());
                    // The sender is kept alive by the test: only stop can end this stream.
                    let _ = keep_tx.lock().unwrap().send(tx);
                    Response::stream(200, "text/event-stream", rx)
                } else {
                    Response {
                        status: 200,
                        headers: Default::default(),
                        body: Body::Forward(Upstream::relay(
                            &r,
                            Target::http("127.0.0.1", up_port),
                            "/",
                            Duration::from_secs(1),
                        )),
                    }
                }
            }),
        )
        .unwrap();
        let port = match front.address() {
            Bound::Tcp(a) => a.port(),
            #[cfg(unix)]
            Bound::Unix(_) => panic!("tcp expected"),
        };
        let client = Client::new(ClientLimits::default()).unwrap();
        let t = Target::http("127.0.0.1", port);
        for _ in 0..5 {
            assert_eq!(client.send(&t, Outgoing::get("/x")).unwrap().status, 200);
        }
        let mut stream = client.open(&t, Outgoing::get("/stream")).unwrap();
        assert_eq!(stream.next_line().unwrap().as_deref(), Some("data: 1"));
        // A raw connection left open and silent, and one in the middle of a head.
        let mut idle = TcpStream::connect(("127.0.0.1", port)).unwrap();
        let mut half = TcpStream::connect(("127.0.0.1", port)).unwrap();
        half.write_all(b"GET / HTT").unwrap();
        // A raw stream reader that leaves.
        let mut raw = TcpStream::connect(("127.0.0.1", port)).unwrap();
        raw.write_all(b"GET /stream HTTP/1.1\r\nhost: x\r\n\r\n")
            .unwrap();
        let mut buf = [0u8; 256];
        let _ = raw.read(&mut buf);

        front.stop().unwrap();
        upstream.stop().unwrap();
        // The kept-alive sender must now see a closed channel.
        let tx = keep_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        let end = Instant::now() + Duration::from_secs(2);
        while tx.send(b"x".to_vec()).is_ok() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(
            tx.send(b"x".to_vec()).is_err(),
            "round {round}: stream sender still open after stop"
        );
        // The client's stream ends (cleanly or with an error) instead of hanging.
        let began = Instant::now();
        while let Ok(Some(_)) = stream.next_line() {
            assert!(began.elapsed() < Duration::from_secs(3));
        }
        drop(stream);
        drop(client);
        let _ = idle.read(&mut buf);
        let _ = half.read(&mut buf);
        drop((idle, half, raw));
    }
    settle("threads", threads, "/proc/self/task");
    settle("file handles", fds, "/proc/self/fd");
}
