//! Loopback tests of the server and the client: transports, limits, the worker pool, streams and
//! stopping. All offline, all with short clocks from `Limits`.

#[cfg(test)]
mod tests {
    use crate::testutil::*;
    use crate::{
        Admission, Handler, Limits, Method, Outgoing, Request, Response, Server, Target, WireError,
        serve,
    };
    use std::io::Write;
    use std::net::TcpStream;
    use std::sync::Arc;
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    fn tcp(server: &crate::Server) -> Target {
        Target::http("127.0.0.1", addr(server).port())
    }

    #[test]
    fn tcp_round_trips_a_request_with_query_headers_and_body() {
        let server = start(quick(), echo);
        let mut out = Outgoing::post_json("/a/b?x=1&y=%20", "{\"k\":1}");
        out.headers.add("idempotency-key", "key-1");
        out.headers.add("last-event-id", "41");
        out.headers.add("cookie", "session=abc");
        out.headers.add("x-multi", "one");
        out.headers.add("x-multi", "two");
        let reply = client().send(&tcp(&server), out).unwrap();
        assert_eq!(reply.status, 200);
        let text = String::from_utf8(reply.body).unwrap();
        assert!(
            text.starts_with("POST /a/b q=x=1&y=%20 peer_local=true\n"),
            "{text}"
        );
        for needle in [
            "idempotency-key: key-1",
            "last-event-id: 41",
            "cookie: session=abc",
            "x-multi: one, two",
            "body={\"k\":1}",
        ] {
            let ok = text.contains(needle)
                || (needle.starts_with("x-multi")
                    && text.contains("x-multi: one")
                    && text.contains("x-multi: two"));
            assert!(ok, "{needle} missing in {text}");
        }
        // Two cookies set by the handler arrive as two header lines.
        assert_eq!(reply.headers.get_all("set-cookie").count(), 2);
        server.stop().unwrap();
    }

    #[test]
    fn stop_does_not_wait_for_the_rest_of_a_request_head() {
        let limits = Limits {
            read: Duration::from_secs(10),
            ..quick()
        };
        let server = start(limits, echo);
        let mut half = TcpStream::connect(addr(&server)).unwrap();
        half.write_all(b"POST /x HTTP/1.1\r\nhost: x\r\n").unwrap();
        // Long enough for the server to have read what was sent.
        std::thread::sleep(Duration::from_millis(300));
        let began = Instant::now();
        server.stop().unwrap();
        assert!(
            began.elapsed() < Duration::from_secs(2),
            "stop took {:?}",
            began.elapsed()
        );
    }

    #[cfg(unix)]
    #[test]
    fn unix_socket_round_trips_and_the_file_goes_away_on_stop() {
        use std::os::unix::fs::PermissionsExt;
        let path = temp_socket("unix");
        let server = serve(crate::Listen::Unix(path.clone()), quick(), Arc::new(echo)).unwrap();
        assert_eq!(server.address(), crate::Bound::Unix(path.clone()));
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "only the owner may use the socket");
        let reply = client()
            .send(&Target::Unix(path.clone()), Outgoing::get("/runner/next"))
            .unwrap();
        assert_eq!(reply.status, 200);
        assert!(String::from_utf8_lossy(&reply.body).contains("peer_local=true"));
        server.stop().unwrap();
        assert!(!path.exists());
    }

    #[cfg(unix)]
    #[test]
    fn listening_refuses_a_path_that_is_a_file_and_replaces_a_stale_socket() {
        let path = temp_socket("stale");
        std::fs::write(&path, b"not a socket").unwrap();
        let err = serve(crate::Listen::Unix(path.clone()), quick(), Arc::new(echo)).unwrap_err();
        assert!(matches!(err, WireError::Listen(_)), "{err}");
        assert_eq!(std::fs::read(&path).unwrap(), b"not a socket");
        std::fs::remove_file(&path).unwrap();
        // A socket file left by a dead server is replaced.
        drop(std::os::unix::net::UnixListener::bind(&path).unwrap());
        let server = serve(crate::Listen::Unix(path.clone()), quick(), Arc::new(echo)).unwrap();
        assert_eq!(
            client()
                .send(&Target::Unix(path), Outgoing::get("/"))
                .unwrap()
                .status,
            200
        );
        server.stop().unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn pipe_round_trips() {
        let name = format!(r"\\.\pipe\wire-test-{}", std::process::id());
        let server = serve(crate::Listen::Pipe(name.clone()), quick(), Arc::new(echo)).unwrap();
        let reply = client()
            .send(&Target::Pipe(name), Outgoing::get("/ping"))
            .unwrap();
        assert_eq!(reply.status, 200);
        server.stop().unwrap();
    }

    #[test]
    fn a_second_server_on_the_same_port_is_refused_with_a_listen_error() {
        let one = start(quick(), echo);
        let err = serve(crate::Listen::Tcp(addr(&one)), quick(), Arc::new(echo)).unwrap_err();
        assert!(matches!(err, WireError::Listen(_)), "{err}");
        one.stop().unwrap();
    }

    #[test]
    fn an_unreachable_port_is_a_connect_error_not_a_hang() {
        let port = {
            let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            l.local_addr().unwrap().port()
        };
        let began = Instant::now();
        let err = client()
            .send(&Target::http("127.0.0.1", port), Outgoing::get("/"))
            .unwrap_err();
        assert!(matches!(err, WireError::Connect(_)), "{err}");
        assert!(began.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn a_head_over_the_header_limit_gets_431() {
        let server = start(quick(), echo);
        let big = "a".repeat(20_000);
        let req = format!("GET / HTTP/1.1\r\nhost: x\r\nx-big: {big}\r\n\r\n");
        let (got, _) = raw(addr(&server), req.as_bytes(), false, Duration::from_secs(2));
        assert_eq!(
            status_of(&got),
            Some(431),
            "{}",
            String::from_utf8_lossy(&got)
        );
        server.stop().unwrap();
    }

    #[test]
    fn a_body_over_the_body_limit_gets_413_declared_or_chunked() {
        let server = start(quick(), echo);
        let declared = format!(
            "POST / HTTP/1.1\r\nhost: x\r\ncontent-length: 5000\r\n\r\n{}",
            "z".repeat(5000)
        );
        let (got, _) = raw(
            addr(&server),
            declared.as_bytes(),
            false,
            Duration::from_secs(2),
        );
        assert_eq!(status_of(&got), Some(413));
        let piece = "y".repeat(700);
        let chunked = format!(
            "POST / HTTP/1.1\r\nhost: x\r\ntransfer-encoding: chunked\r\n\r\n2bc\r\n{piece}\r\n2bc\r\n{piece}\r\n0\r\n\r\n"
        );
        let (got, _) = raw(
            addr(&server),
            chunked.as_bytes(),
            false,
            Duration::from_secs(2),
        );
        assert_eq!(
            status_of(&got),
            Some(413),
            "{}",
            String::from_utf8_lossy(&got)
        );
        // A body exactly at the limit is fine.
        let ok = format!(
            "POST / HTTP/1.1\r\nhost: x\r\ncontent-length: 1024\r\n\r\n{}",
            "q".repeat(1024)
        );
        let (got, _) = raw(addr(&server), ok.as_bytes(), false, Duration::from_secs(2));
        assert_eq!(status_of(&got), Some(200));
        server.stop().unwrap();
    }

    /// A sender that writes all of a refused body before it reads the answer still gets the
    /// answer: the connection is not reset under it.
    #[test]
    fn a_refused_large_body_is_taken_in_so_that_the_answer_arrives() {
        use std::io::{Read, Write};
        let server = start(quick(), echo);
        for round in 0..20 {
            let mut s = std::net::TcpStream::connect(addr(&server)).unwrap();
            s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            let body = vec![b'z'; 1 << 20];
            let head = format!(
                "POST / HTTP/1.1\r\nhost: x\r\ncontent-length: {}\r\n\r\n",
                body.len()
            );
            s.write_all(head.as_bytes()).unwrap();
            s.write_all(&body).unwrap();
            let mut got = Vec::new();
            s.read_to_end(&mut got).unwrap();
            assert_eq!(status_of(&got), Some(413), "round {round}");
        }
        server.stop().unwrap();
    }

    #[test]
    fn a_peer_that_goes_silent_in_the_middle_of_a_head_is_closed_at_the_read_limit() {
        let server = start(quick(), echo);
        let began = Instant::now();
        let (_, closed) = raw(
            addr(&server),
            b"GET / HTTP/1.1\r\nhost: x\r\nx-half",
            false,
            Duration::from_secs(3),
        );
        assert!(closed, "the server must close a half-sent head");
        assert!(
            began.elapsed() < Duration::from_millis(1500),
            "took {:?}",
            began.elapsed()
        );
        assert!(until(Duration::from_secs(1), || server.open_connections() == 0));
        server.stop().unwrap();
    }

    #[test]
    fn a_peer_that_stalls_in_the_middle_of_a_body_is_closed_at_the_read_limit() {
        let server = start(quick(), echo);
        let began = Instant::now();
        let (got, closed) = raw(
            addr(&server),
            b"POST / HTTP/1.1\r\nhost: x\r\ncontent-length: 10\r\n\r\nabc",
            false,
            Duration::from_secs(3),
        );
        assert!(closed, "{}", String::from_utf8_lossy(&got));
        assert!(
            began.elapsed() < Duration::from_millis(1500),
            "took {:?}",
            began.elapsed()
        );
        assert!(until(Duration::from_secs(1), || server.open_connections() == 0));
        server.stop().unwrap();
    }

    #[test]
    fn a_connection_with_no_request_is_closed_at_the_idle_limit() {
        let server = start(quick(), echo);
        let began = Instant::now();
        let mut s = TcpStream::connect(addr(&server)).unwrap();
        let (_, closed) = drain(&mut s, Duration::from_secs(3));
        assert!(closed);
        let took = began.elapsed();
        assert!(
            took >= Duration::from_millis(500) && took < Duration::from_millis(2000),
            "took {took:?}"
        );
        assert!(until(Duration::from_secs(1), || server.open_connections() == 0));
        server.stop().unwrap();
    }

    #[test]
    fn a_reader_that_never_reads_is_cut_off_at_the_write_limit_and_the_slot_returns() {
        let handler = |_r: Request| {
            Response::bytes(200, "application/octet-stream", vec![7u8; 96 * 1024 * 1024])
        };
        let server = start(quick(), handler);
        let mut s = TcpStream::connect(addr(&server)).unwrap();
        s.write_all(b"GET / HTTP/1.1\r\nhost: x\r\n\r\n").unwrap();
        assert!(until(Duration::from_secs(5), || server.open_connections()
            == 0
            && server.busy_workers() == 0));
        drop(s);
        server.stop().unwrap();
    }

    #[test]
    fn when_every_connection_slot_is_taken_the_next_peer_gets_503_and_slots_come_back() {
        let server = start(
            Limits {
                connections: 2,
                ..quick()
            },
            echo,
        );
        let a = TcpStream::connect(addr(&server)).unwrap();
        let b = TcpStream::connect(addr(&server)).unwrap();
        assert!(until(Duration::from_secs(1), || server.open_connections() == 2));
        let (got, closed) = raw(
            addr(&server),
            b"GET / HTTP/1.1\r\nhost: x\r\n\r\n",
            false,
            Duration::from_secs(2),
        );
        assert_eq!(
            status_of(&got),
            Some(503),
            "{}",
            String::from_utf8_lossy(&got)
        );
        assert!(closed);
        drop((a, b));
        assert!(until(Duration::from_secs(2), || server.open_connections() == 0));
        assert_eq!(
            client()
                .send(&tcp(&server), Outgoing::get("/"))
                .unwrap()
                .status,
            200
        );
        server.stop().unwrap();
    }

    #[test]
    fn when_the_worker_pool_is_full_the_next_request_gets_503_and_the_pool_recovers() {
        let (release_tx, release_rx) = mpsc::channel::<()>();
        let release_rx = std::sync::Mutex::new(release_rx);
        let handler = move |r: Request| {
            if r.path == "/slow" {
                let _ = release_rx
                    .lock()
                    .map(|rx| rx.recv_timeout(Duration::from_secs(5)));
            }
            Response::bytes(200, "text/plain", "ok")
        };
        let server = start(
            Limits {
                workers: 1,
                ..quick()
            },
            handler,
        );
        let target = tcp(&server);
        let c = client();
        let slow = {
            let (c, t) = (c.clone(), target.clone());
            std::thread::spawn(move || c.send(&t, Outgoing::get("/slow")))
        };
        assert!(until(Duration::from_secs(2), || server.busy_workers() == 1));
        let busy = c.send(&target, Outgoing::get("/fast")).unwrap();
        assert_eq!(busy.status, 503);
        assert_eq!(busy.headers.get("retry-after"), Some("1"));
        release_tx.send(()).unwrap();
        assert_eq!(slow.join().unwrap().unwrap().status, 200);
        assert!(until(Duration::from_secs(1), || server.busy_workers() == 0));
        assert_eq!(c.send(&target, Outgoing::get("/fast")).unwrap().status, 200);
        server.stop().unwrap();
    }

    #[test]
    fn a_handler_that_panics_gives_500_and_leaks_no_slot() {
        let handler = |r: Request| {
            if r.path == "/boom" {
                panic!("on purpose");
            }
            Response::bytes(200, "text/plain", "ok")
        };
        let server = start(
            Limits {
                workers: 1,
                ..quick()
            },
            handler,
        );
        let c = client();
        assert_eq!(
            c.send(&tcp(&server), Outgoing::get("/boom"))
                .unwrap()
                .status,
            500
        );
        assert!(until(Duration::from_secs(1), || server.busy_workers() == 0));
        assert_eq!(
            c.send(&tcp(&server), Outgoing::get("/ok")).unwrap().status,
            200
        );
        server.stop().unwrap();
    }

    #[test]
    fn a_handler_may_use_a_client_to_call_another_server() {
        let upstream = start(quick(), echo);
        let target = tcp(&upstream);
        let inner = client();
        let handler = move |_r: Request| match inner.send(&target, Outgoing::get("/inner")) {
            Ok(r) => Response::bytes(r.status, "text/plain", r.body),
            Err(e) => Response::bytes(502, "text/plain", e.to_string()),
        };
        let front = start(quick(), handler);
        let reply = client().send(&tcp(&front), Outgoing::get("/")).unwrap();
        assert_eq!(reply.status, 200);
        assert!(String::from_utf8_lossy(&reply.body).starts_with("GET /inner"));
        front.stop().unwrap();
        upstream.stop().unwrap();
    }

    #[test]
    fn a_stream_arrives_piece_by_piece_and_ends_when_the_sender_is_dropped() {
        let (tx, rx) = mpsc::channel::<Vec<u8>>();
        let rx = std::sync::Mutex::new(Some(rx));
        let handler = move |_r: Request| match rx.lock().ok().and_then(|mut g| g.take()) {
            Some(r) => Response::stream(200, "text/event-stream", r),
            None => Response::bytes(409, "text/plain", "once"),
        };
        let server = start(quick(), handler);
        let mut reply = client()
            .open(&tcp(&server), Outgoing::get("/events"))
            .unwrap();
        assert_eq!(reply.status, 200);
        assert_eq!(reply.headers.get("content-type"), Some("text/event-stream"));
        tx.send(b"id: 1\ndata: one\n\n".to_vec()).unwrap();
        assert_eq!(reply.next_line().unwrap().as_deref(), Some("id: 1"));
        assert_eq!(reply.next_line().unwrap().as_deref(), Some("data: one"));
        assert_eq!(reply.next_line().unwrap().as_deref(), Some(""));
        tx.send(b"id: 2\n".to_vec()).unwrap();
        assert_eq!(
            reply.next_chunk().unwrap().as_deref(),
            Some(&b"id: 2\n"[..])
        );
        drop(tx);
        assert!(reply.next_chunk().unwrap().is_none());
        server.stop().unwrap();
    }

    #[test]
    fn a_stream_is_not_cut_by_the_idle_or_read_limit_while_chunks_keep_coming() {
        let (tx, rx) = mpsc::channel::<Vec<u8>>();
        let rx = std::sync::Mutex::new(Some(rx));
        let handler = move |_r: Request| match rx.lock().ok().and_then(|mut g| g.take()) {
            Some(r) => Response::stream(200, "text/event-stream", r),
            None => Response::bytes(409, "text/plain", "once"),
        };
        let server = start(quick(), handler);
        let mut reply = client()
            .open(&tcp(&server), Outgoing::get("/events"))
            .unwrap();
        // Longer in total than idle and read, and silent for stretches shorter than the client's own
        // stream clock: the server must keep the stream open.
        for i in 0..8 {
            std::thread::sleep(Duration::from_millis(250));
            tx.send(format!("data: {i}\n").into_bytes()).unwrap();
            assert_eq!(
                reply.next_line().unwrap().as_deref(),
                Some(format!("data: {i}").as_str())
            );
        }
        drop(tx);
        server.stop().unwrap();
    }

    #[test]
    fn when_the_client_goes_away_the_handlers_sender_sees_a_closed_channel() {
        let (made_tx, made_rx) = mpsc::channel::<mpsc::Sender<Vec<u8>>>();
        let made_tx = std::sync::Mutex::new(made_tx);
        let handler = move |_r: Request| {
            let (tx, rx) = mpsc::channel::<Vec<u8>>();
            let _ = made_tx.lock().map(|m| m.send(tx));
            Response::stream(200, "text/event-stream", rx)
        };
        let server = start(quick(), handler);
        let mut s = TcpStream::connect(addr(&server)).unwrap();
        s.write_all(b"GET /events HTTP/1.1\r\nhost: x\r\n\r\n")
            .unwrap();
        let (head, _) = read_head(&mut s, Duration::from_secs(2));
        assert!(head.starts_with("HTTP/1.1 200"), "{head}");
        let sender = made_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        sender.send(b"data: x\n\n".to_vec()).unwrap();
        drop(s);
        let began = Instant::now();
        let gone = until(Duration::from_secs(3), || {
            sender.send(b": ping\n\n".to_vec()).is_err()
        });
        assert!(gone, "the sender never saw the peer leave");
        assert!(began.elapsed() < Duration::from_secs(2));
        assert!(until(Duration::from_secs(2), || server.open_connections() == 0));
        server.stop().unwrap();
    }

    #[test]
    fn stop_ends_open_streams_and_returns_without_waiting_for_the_sender() {
        let (made_tx, made_rx) = mpsc::channel::<mpsc::Sender<Vec<u8>>>();
        let made_tx = std::sync::Mutex::new(made_tx);
        let handler = move |_r: Request| {
            let (tx, rx) = mpsc::channel::<Vec<u8>>();
            let _ = made_tx.lock().map(|m| m.send(tx));
            Response::stream(200, "text/event-stream", rx)
        };
        let server = start(quick(), handler);
        let mut reply = client()
            .open(&tcp(&server), Outgoing::get("/events"))
            .unwrap();
        let _keep_sender_alive = made_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        let reader = std::thread::spawn(move || reply.next_chunk());
        let began = Instant::now();
        server.stop().unwrap();
        assert!(
            began.elapsed() < Duration::from_millis(350),
            "stop took {:?}",
            began.elapsed()
        );
        let ended = reader.join().unwrap();
        assert!(
            matches!(ended, Ok(None) | Err(_)),
            "the stream must end: {ended:?}"
        );
    }

    #[test]
    fn stop_closes_the_port_and_drop_stops_too() {
        let server = start(quick(), echo);
        let a = addr(&server);
        server.stop().unwrap();
        assert!(TcpStream::connect_timeout(&a, Duration::from_millis(300)).is_err());
        let again = start(quick(), echo);
        let b = addr(&again);
        drop(again);
        assert!(TcpStream::connect_timeout(&b, Duration::from_millis(300)).is_err());
    }

    #[test]
    fn a_reply_over_the_response_cap_is_refused_by_the_client() {
        let handler = |_r: Request| Response::bytes(200, "text/plain", vec![b'x'; 100_000]);
        let server = start(
            Limits {
                body_bytes: 1024,
                ..quick()
            },
            handler,
        );
        let err = client()
            .send(&tcp(&server), Outgoing::get("/"))
            .unwrap_err();
        assert!(matches!(err, WireError::TooLarge(4096)), "{err}");
        server.stop().unwrap();
    }

    #[test]
    fn a_bad_header_or_method_from_the_caller_is_an_input_error_not_a_panic() {
        let server = start(quick(), echo);
        let mut bad = Outgoing::get("/");
        bad.headers.add("x-bad", "line\nbreak");
        assert!(matches!(
            client().send(&tcp(&server), bad),
            Err(WireError::Input(_))
        ));
        let mut odd = Outgoing::get("/");
        odd.method = Method::Other("NOT A METHOD".into());
        assert!(matches!(
            client().send(&tcp(&server), odd),
            Err(WireError::Input(_))
        ));
        server.stop().unwrap();
    }

    #[test]
    fn the_public_signatures_name_no_tokio_hyper_http_or_rustls_type() {
        for (name, src) in [
            ("lib.rs", include_str!("lib.rs")),
            ("types.rs", include_str!("types.rs")),
            ("client.rs", include_str!("client.rs")),
            ("server.rs", include_str!("server.rs")),
            ("error.rs", include_str!("error.rs")),
        ] {
            let mut in_test = false;
            for line in src.lines() {
                in_test |= line.starts_with("#[cfg(test)]");
                let t = line.trim_start();
                let public = t.starts_with("pub ") && !t.starts_with("pub(crate)");
                if in_test || !public || t.starts_with("pub use") || t.starts_with("pub mod") {
                    continue;
                }
                for banned in [
                    "tokio",
                    "hyper",
                    "rustls",
                    "http::",
                    "http_body",
                    "Bytes",
                    "BodyBox",
                ] {
                    assert!(!t.contains(banned), "{name}: {t}");
                }
            }
        }
    }

    /// Refuses every request without the header, and takes at most `x-limit` bytes of the others.
    struct Door;

    impl Handler for Door {
        fn admit(&self, head: &Request) -> Admission {
            assert!(head.body.is_empty());
            if head.headers.get("x-key").is_none() {
                return Admission::Refuse(Response::bytes(401, "text/plain", "who are you"));
            }
            let limit = head.headers.get("x-limit").and_then(|v| v.parse().ok());
            Admission::Read {
                body_limit: limit.unwrap_or(64),
                then: Box::new(|request| {
                    Response::bytes(200, "text/plain", request.body.len().to_string())
                }),
            }
        }

        fn handle(&self, _: Request) -> Response {
            Response::bytes(500, "text/plain", "never asked")
        }
    }

    const BIG: usize = 32 * 1024 * 1024;

    fn door() -> Server {
        let limits = Limits {
            body_bytes: 64 * 1024 * 1024,
            ..quick()
        };
        start(limits, Door)
    }

    #[test]
    fn a_refused_request_has_none_of_its_body_read() {
        let server = door();
        let head = format!("PUT /blob HTTP/1.1\r\nhost: x\r\ncontent-length: {BIG}\r\n\r\n");
        let mut s = TcpStream::connect(addr(&server)).expect("connect");
        s.write_all(head.as_bytes()).unwrap();
        let (answer, closed) = drain(&mut s, Duration::from_secs(5));
        assert_eq!(status_of(&answer), Some(401));
        assert!(closed);
        assert!(String::from_utf8_lossy(&answer).contains("connection: close"));
        // Exactly the head was read, and what is sent now is read by nobody.
        let _ = s.write_all(&vec![b'a'; 1 << 20]);
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(server.bytes_received(), head.len() as u64);
    }

    #[test]
    fn a_caller_who_sends_a_big_body_at_once_is_refused_and_it_is_not_read() {
        for head in [
            format!("PUT /blob HTTP/1.1\r\nhost: x\r\ncontent-length: {BIG}\r\n\r\n"),
            "PUT /blob HTTP/1.1\r\nhost: x\r\ntransfer-encoding: chunked\r\n\r\n2000000\r\n".into(),
        ] {
            let server = door();
            let mut s = TcpStream::connect(addr(&server)).expect("connect");
            let mut writer = s.try_clone().unwrap();
            let sending = std::thread::spawn(move || {
                let _ = writer.write_all(head.as_bytes());
                let piece = vec![b'a'; 64 * 1024];
                let mut sent = 0;
                while sent < BIG && writer.write_all(&piece).is_ok() {
                    sent += piece.len();
                }
                sent
            });
            let (_, closed) = drain(&mut s, Duration::from_secs(5));
            let sent = sending.join().unwrap();
            assert!(closed && sent < BIG, "{sent}");
            // At most what one look at the socket holds, of 32 MiB offered.
            let read = server.bytes_received();
            assert!(read <= 64 * 1024, "{read}");
        }
    }

    #[test]
    fn an_admitted_request_is_held_to_its_own_limit() {
        let server = door();
        let send = |length: usize, chunked: bool| {
            let framing = if chunked {
                format!("transfer-encoding: chunked\r\n\r\n{length:x}\r\n")
            } else {
                format!("content-length: {length}\r\n\r\n")
            };
            let mut text = format!(
                "POST / HTTP/1.1\r\nhost: x\r\nx-key: k\r\nx-limit: 10\r\nconnection: close\r\n{framing}{}",
                "a".repeat(length)
            );
            if chunked {
                text.push_str("\r\n0\r\n\r\n");
            }
            raw(
                addr(&server),
                text.as_bytes(),
                false,
                Duration::from_secs(5),
            )
            .0
        };
        for chunked in [false, true] {
            assert_eq!(status_of(&send(10, chunked)), Some(200), "{chunked}");
            assert_eq!(status_of(&send(11, chunked)), Some(413), "{chunked}");
        }
    }

    #[test]
    fn a_refused_request_without_a_body_keeps_its_connection() {
        let server = door();
        let two = "GET / HTTP/1.1\r\nhost: x\r\n\r\nGET / HTTP/1.1\r\nhost: x\r\nconnection: close\r\n\r\n";
        let (answer, _) = raw(addr(&server), two.as_bytes(), false, Duration::from_secs(5));
        let text = String::from_utf8_lossy(&answer);
        assert_eq!(text.matches("HTTP/1.1 401").count(), 2, "{text}");
    }
}
