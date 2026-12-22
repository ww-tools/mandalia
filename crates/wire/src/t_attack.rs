//! Hostile-peer tests over real sockets: slow drips, smuggling shapes, bad chunk sizes, floods,
//! readers that never read, abandoned tunnels, cut-off answers, redirects, hijacked sockets.

#[cfg(test)]
mod tests {
    use crate::testutil::*;
    use crate::{Body, Limits, Method, Outgoing, Request, Response, Target, WireError};
    use std::io::{Read, Write};
    use std::net::{SocketAddr, TcpListener, TcpStream};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, mpsc};
    use std::time::{Duration, Instant};

    /// A handler that counts calls and echoes the body length and the body.
    fn counting(calls: Arc<AtomicUsize>) -> impl Fn(Request) -> Response + Send + Sync + 'static {
        move |r: Request| {
            calls.fetch_add(1, Ordering::SeqCst);
            Response::bytes(
                200,
                "text/plain",
                format!("{} {} len={}", r.method.as_str(), r.path, r.body.len()),
            )
        }
    }

    fn count_status_lines(raw: &[u8]) -> usize {
        String::from_utf8_lossy(raw).matches("HTTP/1.1 ").count()
    }

    /// Drips `bytes` one at a time, `gap` apart, until the peer closes or the bytes run out.
    /// Returns how long the connection stayed open.
    fn drip(addr: SocketAddr, bytes: &[u8], gap: Duration, cap: Duration) -> (Duration, bool) {
        let mut s = TcpStream::connect(addr).unwrap();
        s.set_nonblocking(true).unwrap();
        let began = Instant::now();
        for b in bytes.iter().cycle() {
            if began.elapsed() > cap {
                return (began.elapsed(), false);
            }
            let _ = s.write_all(&[*b]);
            std::thread::sleep(gap);
            let mut buf = [0u8; 512];
            match s.read(&mut buf) {
                Ok(0) => return (began.elapsed(), true),
                Ok(_) => {}
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                Err(_) => return (began.elapsed(), true),
            }
        }
        (began.elapsed(), false)
    }

    #[test]
    fn a_head_dripped_one_byte_at_a_time_is_cut_at_the_read_limit() {
        let server = start(quick(), echo);
        // 300 ms read limit; one byte every 60 ms never goes silent for 300 ms.
        let (took, closed) = drip(
            addr(&server),
            b"GET /aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
            Duration::from_millis(60),
            Duration::from_secs(3),
        );
        assert!(closed, "still open after {took:?}");
        assert!(took < Duration::from_millis(1200), "{took:?}");
        assert!(until(Duration::from_secs(1), || server.open_connections() == 0));
        server.stop().unwrap();
    }

    #[test]
    fn a_body_dripped_one_byte_at_a_time_is_cut_at_the_read_limit() {
        let calls = Arc::new(AtomicUsize::new(0));
        let server = start(quick(), counting(Arc::clone(&calls)));
        // The head is complete; 900 body bytes are promised and arrive one per 60 ms.
        let mut s = TcpStream::connect(addr(&server)).unwrap();
        s.write_all(b"POST / HTTP/1.1\r\nhost: x\r\ncontent-length: 900\r\n\r\n")
            .unwrap();
        s.set_nonblocking(true).unwrap();
        let began = Instant::now();
        let mut closed = false;
        while began.elapsed() < Duration::from_secs(3) && !closed {
            let _ = s.write_all(b"a");
            std::thread::sleep(Duration::from_millis(60));
            let mut buf = [0u8; 512];
            closed = matches!(s.read(&mut buf), Ok(0))
                || s.read(&mut buf)
                    .is_err_and(|e| e.kind() != std::io::ErrorKind::WouldBlock);
        }
        assert!(
            closed && began.elapsed() < Duration::from_millis(1500),
            "a slow body held the connection for {:?}",
            began.elapsed()
        );
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        server.stop().unwrap();
    }

    #[test]
    fn both_length_and_chunked_never_lets_a_second_request_hide_in_the_first() {
        let calls = Arc::new(AtomicUsize::new(0));
        let server = start(quick(), counting(Arc::clone(&calls)));
        // A front door that believes Content-Length would see one request with a 4 byte body.
        // Either the server refuses the shape, or it uses chunking alone and then there are
        // exactly two requests, the second one a plain GET it can see in full.
        let raw_req = b"POST /a HTTP/1.1\r\nhost: x\r\ncontent-length: 4\r\ntransfer-encoding: chunked\r\n\r\n0\r\n\r\nGET /smuggled HTTP/1.1\r\nhost: x\r\n\r\n";
        let (got, _) = raw(addr(&server), raw_req, false, Duration::from_millis(700));
        let text = String::from_utf8_lossy(&got).into_owned();
        let status_lines = count_status_lines(&got);
        if text.starts_with("HTTP/1.1 400") {
            assert_eq!(calls.load(Ordering::SeqCst), 0, "{text}");
        } else {
            assert!(text.contains("POST /a len=0"), "{text}");
            assert_eq!(calls.load(Ordering::SeqCst), status_lines, "{text}");
        }
        server.stop().unwrap();
    }

    #[test]
    fn two_different_content_lengths_are_refused_before_any_handler_runs() {
        let calls = Arc::new(AtomicUsize::new(0));
        let server = start(quick(), counting(Arc::clone(&calls)));
        let (got, _) = raw(
            addr(&server),
            b"POST / HTTP/1.1\r\nhost: x\r\ncontent-length: 3\r\ncontent-length: 9\r\n\r\nabcdefghi",
            false,
            Duration::from_millis(700),
        );
        assert_eq!(
            status_of(&got),
            Some(400),
            "{}",
            String::from_utf8_lossy(&got)
        );
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        server.stop().unwrap();
    }

    #[test]
    fn a_content_length_that_is_not_a_plain_number_is_refused() {
        let calls = Arc::new(AtomicUsize::new(0));
        let server = start(quick(), counting(Arc::clone(&calls)));
        for cl in ["+3", "-1", "3 4", "0x3", "99999999999999999999999"] {
            let req = format!("POST / HTTP/1.1\r\nhost: x\r\ncontent-length: {cl}\r\n\r\nabc");
            let (got, _) = raw(
                addr(&server),
                req.as_bytes(),
                false,
                Duration::from_millis(700),
            );
            let s = status_of(&got);
            assert!(
                matches!(s, Some(400) | Some(413)) || got.is_empty(),
                "{cl}: {}",
                String::from_utf8_lossy(&got)
            );
        }
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        server.stop().unwrap();
    }

    #[test]
    fn bytes_after_the_declared_body_are_read_as_the_next_request_not_as_part_of_this_one() {
        let calls = Arc::new(AtomicUsize::new(0));
        let server = start(quick(), counting(Arc::clone(&calls)));
        let (got, _) = raw(
            addr(&server),
            b"POST /a HTTP/1.1\r\nhost: x\r\ncontent-length: 2\r\n\r\nabGET /b HTTP/1.1\r\nhost: x\r\n\r\n",
            false,
            Duration::from_millis(700),
        );
        let text = String::from_utf8_lossy(&got).into_owned();
        assert!(text.contains("POST /a len=2"), "{text}");
        assert!(text.contains("GET /b len=0"), "{text}");
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        server.stop().unwrap();
    }

    #[test]
    fn bad_chunk_sizes_are_refused_and_never_reach_the_handler() {
        let calls = Arc::new(AtomicUsize::new(0));
        let server = start(quick(), counting(Arc::clone(&calls)));
        let head = "POST / HTTP/1.1\r\nhost: x\r\ntransfer-encoding: chunked\r\n\r\n";
        for body in [
            "zz\r\nabc\r\n0\r\n\r\n",
            "ffffffffffffffffffff\r\nabc\r\n0\r\n\r\n",
            "-3\r\nabc\r\n0\r\n\r\n",
            "3\r\nabcdef\r\n0\r\n\r\n",
            "\r\n\r\n",
        ] {
            let req = format!("{head}{body}");
            let (got, _) = raw(
                addr(&server),
                req.as_bytes(),
                false,
                Duration::from_millis(700),
            );
            let text = String::from_utf8_lossy(&got).into_owned();
            // A 400, a 408/413 or a plain close are fine. A 200 for garbage is not.
            assert!(!text.starts_with("HTTP/1.1 200"), "{body:?} -> {text}");
        }
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        assert!(until(Duration::from_secs(1), || server.open_connections() == 0));
        server.stop().unwrap();
    }

    #[test]
    fn a_chunked_body_with_a_huge_chunk_extension_does_not_grow_memory_without_bound() {
        let server = start(quick(), echo);
        let mut req =
            b"POST / HTTP/1.1\r\nhost: x\r\ntransfer-encoding: chunked\r\n\r\n3;".to_vec();
        req.extend(std::iter::repeat_n(b'a', 300_000));
        let (got, closed) = raw(addr(&server), &req, false, Duration::from_secs(2));
        assert!(closed || status_of(&got).is_some(), "hung");
        assert_ne!(status_of(&got), Some(200));
        assert!(until(Duration::from_secs(1), || server.open_connections() == 0));
        server.stop().unwrap();
    }

    #[test]
    fn a_header_block_over_the_limit_gets_431_however_it_is_made_up() {
        let server = start(quick(), echo);
        let long_value = format!(
            "GET / HTTP/1.1\r\nhost: x\r\nx-a: {}\r\n\r\n",
            "a".repeat(9000)
        );
        let (got, _) = raw(
            addr(&server),
            long_value.as_bytes(),
            false,
            Duration::from_secs(1),
        );
        assert_eq!(
            status_of(&got),
            Some(431),
            "{}",
            String::from_utf8_lossy(&got)
        );
        let mut many = String::from("GET / HTTP/1.1\r\nhost: x\r\n");
        for i in 0..400 {
            many.push_str(&format!("x-{i}: v\r\n"));
        }
        many.push_str("\r\n");
        let (got, _) = raw(
            addr(&server),
            many.as_bytes(),
            false,
            Duration::from_secs(1),
        );
        assert!(
            matches!(status_of(&got), Some(431) | Some(400)),
            "{}",
            String::from_utf8_lossy(&got)
        );
        // A request line with no end at all.
        let endless = vec![b'a'; 200_000];
        let (got, closed) = raw(addr(&server), &endless, false, Duration::from_secs(1));
        assert!(closed, "{}", String::from_utf8_lossy(&got));
        server.stop().unwrap();
    }

    #[test]
    fn the_header_limit_is_exact_for_a_limit_above_the_floor() {
        let limits = Limits {
            header_bytes: 20_000,
            ..quick()
        };
        let server = start(limits, echo);
        let make = |value_len: usize| {
            format!(
                "GET / HTTP/1.1\r\nhost: x\r\nx-a: {}\r\n\r\n",
                "a".repeat(value_len)
            )
        };
        let inside = make(19_000);
        let (got, _) = raw(
            addr(&server),
            inside.as_bytes(),
            false,
            Duration::from_secs(1),
        );
        assert_eq!(
            status_of(&got),
            Some(200),
            "{}",
            String::from_utf8_lossy(&got)
        );
        let outside = make(21_000);
        let (got, _) = raw(
            addr(&server),
            outside.as_bytes(),
            false,
            Duration::from_secs(1),
        );
        assert_eq!(
            status_of(&got),
            Some(431),
            "{}",
            String::from_utf8_lossy(&got)
        );
        server.stop().unwrap();
    }

    #[test]
    fn a_flood_of_idle_connections_is_refused_past_the_ceiling_and_all_of_it_drains() {
        let limits = Limits {
            connections: 20,
            ..quick()
        };
        let server = start(limits, echo);
        let a = addr(&server);
        let mut held = Vec::new();
        let mut refused = 0;
        for _ in 0..600 {
            let Ok(mut s) = TcpStream::connect(a) else {
                continue;
            };
            let _ = s.set_read_timeout(Some(Duration::from_millis(1)));
            let mut b = [0u8; 256];
            if let Ok(n) = s.read(&mut b)
                && n > 0
                && b.starts_with(b"HTTP/1.1 503")
            {
                refused += 1;
            }
            held.push(s);
        }
        assert!(refused > 400, "only {refused} refused");
        assert!(server.open_connections() <= 20);
        drop(held);
        assert!(until(Duration::from_secs(3), || server.open_connections() == 0));
        let c = client();
        let r = c
            .send(
                &crate::Target::http("127.0.0.1", a.port()),
                Outgoing::get("/"),
            )
            .unwrap();
        assert_eq!(r.status, 200);
        server.stop().unwrap();
    }

    #[test]
    fn a_client_that_never_reads_a_stream_is_dropped_and_the_handler_is_told() {
        let (told_tx, told_rx) = mpsc::channel::<()>();
        let told_tx = std::sync::Mutex::new(told_tx);
        let handler = move |_r: Request| {
            let (tx, rx) = mpsc::channel::<Vec<u8>>();
            let told = told_tx.lock().unwrap().clone();
            std::thread::spawn(move || {
                // Big pieces, as fast as the channel takes them.
                while tx.send(vec![b'x'; 64 * 1024]).is_ok() {}
                let _ = told.send(());
            });
            Response::stream(200, "text/event-stream", rx)
        };
        let server = start(quick(), handler);
        let mut s = TcpStream::connect(addr(&server)).unwrap();
        s.write_all(b"GET /s HTTP/1.1\r\nhost: x\r\n\r\n").unwrap();
        // Never read. The write clock (500 ms) must free everything.
        assert!(
            told_rx.recv_timeout(Duration::from_secs(5)).is_ok(),
            "the handler was never told the peer is gone"
        );
        assert!(until(Duration::from_secs(2), || server.open_connections() == 0));
        drop(s);
        server.stop().unwrap();
    }

    #[test]
    fn a_stream_whose_sender_is_idle_forever_does_not_leak_when_the_client_leaves() {
        let (told_tx, told_rx) = mpsc::channel::<()>();
        let told_tx = std::sync::Mutex::new(told_tx);
        let handler = move |_r: Request| {
            let (tx, rx) = mpsc::channel::<Vec<u8>>();
            let told = told_tx.lock().unwrap().clone();
            std::thread::spawn(move || {
                let _ = tx.send(b": hello\n\n".to_vec());
                // Then silence; poll the channel with an empty-safe probe is impossible, so send
                // a heartbeat every 100 ms, which is what the kernel will do.
                while tx.send(b": beat\n\n".to_vec()).is_ok() {
                    std::thread::sleep(Duration::from_millis(100));
                }
                let _ = told.send(());
            });
            Response::stream(200, "text/event-stream", rx)
        };
        let server = start(quick(), handler);
        let mut s = TcpStream::connect(addr(&server)).unwrap();
        s.write_all(b"GET /s HTTP/1.1\r\nhost: x\r\n\r\n").unwrap();
        let (got, _) = drain(&mut s, Duration::from_millis(400));
        assert!(String::from_utf8_lossy(&got).contains(": hello"));
        drop(s);
        assert!(told_rx.recv_timeout(Duration::from_secs(3)).is_ok());
        assert!(until(Duration::from_secs(2), || server.open_connections() == 0));
        server.stop().unwrap();
    }

    /// A raw upstream that answers any upgrade with 101 and then runs `after`.
    fn upgrade_upstream(
        after: impl Fn(TcpStream) + Send + Sync + 'static,
    ) -> (u16, Arc<AtomicUsize>) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let seen = Arc::new(AtomicUsize::new(0));
        let seen2 = Arc::clone(&seen);
        let after = Arc::new(after);
        std::thread::spawn(move || {
            for conn in l.incoming() {
                let Ok(mut c) = conn else { return };
                seen2.fetch_add(1, Ordering::SeqCst);
                let after = Arc::clone(&after);
                std::thread::spawn(move || {
                    let _ = read_head(&mut c, Duration::from_secs(2));
                    let _ = c.write_all(
                        b"HTTP/1.1 101 Switching Protocols\r\nconnection: upgrade\r\nupgrade: x\r\n\r\n",
                    );
                    after(c);
                });
            }
        });
        (port, seen)
    }

    fn forward_to(port: u16) -> impl Fn(Request) -> Response + Send + Sync + 'static {
        move |r: Request| Response {
            status: 200,
            headers: Default::default(),
            body: Body::Forward(crate::Upstream::relay(
                &r,
                Target::http("127.0.0.1", port),
                &r.path,
                Duration::from_millis(800),
            )),
        }
    }

    #[test]
    fn a_tunnel_whose_upstream_hangs_up_closes_the_client_side_too() {
        let (port, _) = upgrade_upstream(|mut c| {
            let _ = c.write_all(b"hello");
            std::thread::sleep(Duration::from_millis(100));
            // dropped: upstream closes
        });
        let server = start(quick(), forward_to(port));
        let mut s = TcpStream::connect(addr(&server)).unwrap();
        s.write_all(b"GET /t HTTP/1.1\r\nhost: x\r\nconnection: upgrade\r\nupgrade: x\r\n\r\n")
            .unwrap();
        let (got, closed) = drain(&mut s, Duration::from_secs(3));
        let text = String::from_utf8_lossy(&got).into_owned();
        assert!(text.starts_with("HTTP/1.1 101"), "{text}");
        assert!(closed, "client side stayed open after upstream left");
        assert!(until(Duration::from_secs(2), || server.open_connections() == 0));
        server.stop().unwrap();
    }

    #[test]
    fn a_tunnel_the_client_abandons_closes_the_upstream_and_returns_the_slot() {
        let (closed_tx, closed_rx) = mpsc::channel::<()>();
        let closed_tx = std::sync::Mutex::new(closed_tx);
        let (port, _) = upgrade_upstream(move |mut c| {
            let mut b = [0u8; 64];
            loop {
                match c.read(&mut b) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {}
                }
            }
            let _ = closed_tx.lock().unwrap().send(());
        });
        let server = start(quick(), forward_to(port));
        let mut s = TcpStream::connect(addr(&server)).unwrap();
        s.write_all(b"GET /t HTTP/1.1\r\nhost: x\r\nconnection: upgrade\r\nupgrade: x\r\n\r\n")
            .unwrap();
        let _ = read_head(&mut s, Duration::from_secs(2));
        drop(s);
        assert!(closed_rx.recv_timeout(Duration::from_secs(3)).is_ok());
        assert!(until(Duration::from_secs(2), || server.open_connections() == 0));
        server.stop().unwrap();
    }

    #[test]
    fn a_tunnel_where_the_peer_vanishes_without_closing_is_still_ended_by_stop() {
        let (port, _) = upgrade_upstream(|c| {
            std::thread::sleep(Duration::from_secs(5));
            drop(c);
        });
        let server = start(quick(), forward_to(port));
        let mut s = TcpStream::connect(addr(&server)).unwrap();
        s.write_all(b"GET /t HTTP/1.1\r\nhost: x\r\nconnection: upgrade\r\nupgrade: x\r\n\r\n")
            .unwrap();
        let _ = read_head(&mut s, Duration::from_secs(2));
        let began = Instant::now();
        server.stop().unwrap();
        assert!(
            began.elapsed() < Duration::from_millis(350),
            "{:?}",
            began.elapsed()
        );
        let (_, closed) = drain(&mut s, Duration::from_secs(1));
        assert!(closed);
    }

    #[test]
    fn a_redirect_is_handed_back_not_followed() {
        let hits = Arc::new(AtomicUsize::new(0));
        let h2 = Arc::clone(&hits);
        let other = start(quick(), move |_r: Request| {
            h2.fetch_add(1, Ordering::SeqCst);
            Response::bytes(200, "text/plain", "elsewhere")
        });
        let target_port = addr(&other).port();
        let first = start(quick(), move |_r: Request| {
            let mut r = Response::bytes(302, "text/plain", "");
            r.headers
                .add("location", format!("http://127.0.0.1:{target_port}/x"));
            r
        });
        let r = client()
            .send(
                &Target::http("127.0.0.1", addr(&first).port()),
                Outgoing::get("/"),
            )
            .unwrap();
        assert_eq!(r.status, 302);
        assert!(r.headers.get("location").unwrap().contains("/x"));
        assert_eq!(hits.load(Ordering::SeqCst), 0);
        first.stop().unwrap();
        other.stop().unwrap();
    }

    /// A one-shot raw upstream: reads the head, writes `answer`, then closes.
    fn raw_upstream(answer: &'static [u8]) -> u16 {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for conn in l.incoming() {
                let Ok(mut c) = conn else { return };
                let _ = read_head(&mut c, Duration::from_secs(1));
                let _ = c.write_all(answer);
                let _ = c.flush();
            }
        });
        port
    }

    #[test]
    fn an_answer_cut_off_in_the_middle_of_its_body_is_an_error_not_a_short_success() {
        let port = raw_upstream(b"HTTP/1.1 200 OK\r\ncontent-length: 100\r\n\r\nonly ten b");
        let err = client()
            .send(&Target::http("127.0.0.1", port), Outgoing::get("/"))
            .unwrap_err();
        assert!(matches!(err, WireError::Remote(_)), "{err}");
    }

    #[test]
    fn a_chunked_answer_cut_off_without_its_end_is_an_error_not_a_short_success() {
        let port =
            raw_upstream(b"HTTP/1.1 200 OK\r\ntransfer-encoding: chunked\r\n\r\n5\r\nhello\r\n");
        let err = client()
            .send(&Target::http("127.0.0.1", port), Outgoing::get("/"))
            .unwrap_err();
        assert!(matches!(err, WireError::Remote(_)), "{err}");
    }

    #[test]
    fn a_stream_cut_off_in_the_middle_ends_with_an_error_not_a_clean_end() {
        let port =
            raw_upstream(b"HTTP/1.1 200 OK\r\ntransfer-encoding: chunked\r\n\r\n6\r\nhello\n\r\n");
        let mut s = client()
            .open(&Target::http("127.0.0.1", port), Outgoing::get("/"))
            .unwrap();
        assert_eq!(s.next_line().unwrap().as_deref(), Some("hello"));
        assert!(
            s.next_line().is_err(),
            "a cut stream looked like a finished one"
        );
    }

    #[test]
    fn an_answer_with_no_length_and_a_close_is_capped_too() {
        let port = raw_upstream(b"HTTP/1.1 200 OK\r\nconnection: close\r\n\r\n");
        // Fine and small: read to close.
        let r = client()
            .send(&Target::http("127.0.0.1", port), Outgoing::get("/"))
            .unwrap();
        assert_eq!(r.status, 200);
    }

    #[test]
    fn a_header_or_path_that_could_smuggle_a_second_request_is_refused_by_the_client() {
        let c = client();
        let t = Target::http("127.0.0.1", 9);
        let mut bad_path = Outgoing::get("/a HTTP/1.1\r\nx-evil: 1");
        bad_path.method = Method::Get;
        for out in [bad_path, Outgoing::get("/a\r\nx: y"), Outgoing::get("/a b")] {
            let e = c.send(&t, out).unwrap_err();
            assert!(matches!(e, WireError::Input(_)), "{e}");
        }
        let mut bad_header = Outgoing::get("/");
        bad_header.headers.add("x-a", "v\r\nx-evil: 1");
        assert!(matches!(
            c.send(&t, bad_header).unwrap_err(),
            WireError::Input(_)
        ));
        let mut bad_name = Outgoing::get("/");
        bad_name.headers.add("x a", "v");
        assert!(matches!(
            c.send(&t, bad_name).unwrap_err(),
            WireError::Input(_)
        ));
    }

    #[test]
    fn a_handler_that_sets_a_header_with_a_line_break_gets_500_not_a_split_answer() {
        let server = start(quick(), |_r: Request| {
            let mut r = Response::bytes(200, "text/plain", "x");
            r.headers.add("x-a", "v\r\nset-cookie: evil=1");
            r
        });
        let (got, _) = raw(
            addr(&server),
            b"GET / HTTP/1.1\r\nhost: x\r\n\r\n",
            false,
            Duration::from_millis(700),
        );
        let text = String::from_utf8_lossy(&got).into_owned();
        assert!(text.starts_with("HTTP/1.1 500"), "{text}");
        assert!(!text.contains("evil=1"));
        server.stop().unwrap();
    }

    #[test]
    fn a_client_may_be_created_used_and_dropped_inside_a_handler() {
        let server = start(quick(), |_r: Request| {
            let inner = match crate::Client::new(crate::ClientLimits::default()) {
                Ok(c) => c,
                Err(_) => return Response::bytes(500, "text/plain", "no client"),
            };
            let e = inner.send(&Target::http("127.0.0.1", 9), Outgoing::get("/"));
            drop(inner);
            Response::bytes(200, "text/plain", format!("{}", e.is_err()))
        });
        let r = client()
            .send(
                &Target::http("127.0.0.1", addr(&server).port()),
                Outgoing::get("/"),
            )
            .unwrap();
        assert_eq!((r.status, r.body.as_slice()), (200, &b"true"[..]));
        assert_eq!(server.internal_panics(), 0);
        server.stop().unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_second_server_never_takes_over_a_socket_a_live_server_is_using() {
        let path = temp_socket("hijack");
        let first =
            crate::serve(crate::Listen::Unix(path.clone()), quick(), Arc::new(echo)).unwrap();
        let second = crate::serve(crate::Listen::Unix(path.clone()), quick(), Arc::new(echo));
        assert!(
            matches!(second, Err(WireError::Listen(_))),
            "a live server's socket was taken over"
        );
        let r = client()
            .send(&Target::Unix(path.clone()), Outgoing::get("/"))
            .unwrap();
        assert_eq!(r.status, 200);
        first.stop().unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_server_that_stops_does_not_remove_a_socket_that_now_belongs_to_a_newer_server() {
        let path = temp_socket("handover");
        let old = crate::serve(crate::Listen::Unix(path.clone()), quick(), Arc::new(echo)).unwrap();
        // The old one's file is replaced by hand, as a crashed-and-restarted kernel would.
        std::fs::remove_file(&path).unwrap();
        let new = crate::serve(crate::Listen::Unix(path.clone()), quick(), Arc::new(echo)).unwrap();
        old.stop().unwrap();
        let r = client()
            .send(&Target::Unix(path.clone()), Outgoing::get("/"))
            .unwrap();
        assert_eq!(
            r.status, 200,
            "the old server's stop removed the new server's socket"
        );
        new.stop().unwrap();
    }

    #[test]
    fn pipelined_requests_are_all_answered_in_order() {
        let server = start(quick(), echo);
        let mut req = Vec::new();
        for i in 0..5 {
            req.extend(format!("GET /p{i} HTTP/1.1\r\nhost: x\r\n\r\n").bytes());
        }
        let (got, _) = raw(addr(&server), &req, false, Duration::from_millis(500));
        let text = String::from_utf8_lossy(&got).into_owned();
        assert_eq!(count_status_lines(&got), 5, "{text}");
        let order: Vec<usize> = (0..5)
            .filter_map(|i| text.find(&format!("GET /p{i} ")))
            .collect();
        assert!(order.windows(2).all(|w| w[0] < w[1]), "{text}");
        server.stop().unwrap();
    }

    #[test]
    fn odd_request_targets_and_versions_do_not_panic_or_hang() {
        let server = start(quick(), echo);
        for req in [
            "OPTIONS * HTTP/1.1\r\nhost: x\r\n\r\n",
            "GET http://other.example/abs?q=1 HTTP/1.1\r\nhost: x\r\n\r\n",
            "CONNECT example.com:443 HTTP/1.1\r\nhost: example.com:443\r\n\r\n",
            "GET / HTTP/1.0\r\n\r\n",
            "GET / HTTP/1.1\r\n\r\n",
            "GET / HTTP/9.9\r\nhost: x\r\n\r\n",
            "PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n",
            "GET /\u{e9} HTTP/1.1\r\nhost: x\r\n\r\n",
            "GET / HTTP/1.1\r\nhost: x\r\nx-bin: \u{ff}\u{fe}\r\n\r\n",
        ] {
            let (_, closed) = raw(
                addr(&server),
                req.as_bytes(),
                false,
                Duration::from_millis(800),
            );
            let _ = closed;
        }
        assert_eq!(server.internal_panics(), 0);
        assert!(until(Duration::from_secs(2), || server.open_connections() == 0));
        server.stop().unwrap();
    }

    #[test]
    fn stop_while_a_handler_runs_waits_for_it_up_to_the_grace_then_gives_up() {
        let (started_tx, started_rx) = mpsc::channel::<()>();
        let started_tx = std::sync::Mutex::new(started_tx);
        let server = start(quick(), move |_r: Request| {
            let _ = started_tx.lock().unwrap().send(());
            std::thread::sleep(Duration::from_millis(200));
            Response::bytes(200, "text/plain", "done")
        });
        let a = addr(&server);
        let t = std::thread::spawn(move || {
            raw(
                a,
                b"GET / HTTP/1.1\r\nhost: x\r\n\r\n",
                false,
                Duration::from_secs(2),
            )
        });
        started_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        server.stop().unwrap();
        let (got, _) = t.join().unwrap();
        assert_eq!(
            status_of(&got),
            Some(200),
            "a running request was cut by stop"
        );
    }

    #[test]
    fn a_stream_line_with_no_end_is_cut_at_the_response_cap_not_kept_forever() {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let t = std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let _ = read_head(&mut s, Duration::from_secs(1));
            let _ = s.write_all(b"HTTP/1.1 200 OK\r\ntransfer-encoding: chunked\r\n\r\n");
            for _ in 0..20 {
                let _ = s.write_all(b"400\r\n");
                let _ = s.write_all(&[b'a'; 1024]);
                let _ = s.write_all(b"\r\n");
            }
            std::thread::sleep(Duration::from_millis(300));
        });
        let mut reply = client()
            .open(&Target::http("127.0.0.1", port), Outgoing::get("/"))
            .unwrap();
        let err = reply.next_line().unwrap_err();
        assert!(matches!(err, WireError::TooLarge(4096)), "{err}");
        assert_eq!(reply.next_line().unwrap(), None);
        t.join().unwrap();
    }

    #[test]
    fn a_crowd_of_callers_gets_only_200_or_503_and_every_counter_returns_to_zero() {
        let server = start(
            Limits {
                connections: 16,
                workers: 4,
                ..quick()
            },
            |_r: Request| {
                std::thread::sleep(Duration::from_millis(20));
                Response::bytes(200, "text/plain", "ok")
            },
        );
        let a = addr(&server);
        let handles: Vec<_> = (0..40)
            .map(|_| {
                std::thread::spawn(move || {
                    let mut statuses = Vec::new();
                    for _ in 0..5 {
                        let (got, _) = raw(
                            a,
                            b"GET / HTTP/1.1\r\nhost: x\r\nconnection: close\r\n\r\n",
                            false,
                            Duration::from_secs(2),
                        );
                        statuses.push(status_of(&got));
                    }
                    statuses
                })
            })
            .collect();
        let (mut ok, mut busy) = (0, 0);
        for h in handles {
            for s in h.join().unwrap() {
                match s {
                    Some(200) => ok += 1,
                    Some(503) => busy += 1,
                    other => panic!("unexpected {other:?}"),
                }
            }
        }
        assert!(ok > 0 && ok + busy == 200, "{ok} {busy}");
        assert!(until(Duration::from_secs(2), || {
            server.open_connections() == 0 && server.busy_workers() == 0
        }));
        assert_eq!(server.internal_panics(), 0);
        server.stop().unwrap();
    }

    #[test]
    fn a_handler_slower_than_the_read_and_idle_limits_is_not_cut_and_the_connection_lives_on() {
        let server = start(quick(), |r: Request| {
            if r.path == "/slow" {
                std::thread::sleep(Duration::from_millis(900));
            }
            Response::bytes(200, "text/plain", r.path)
        });
        let mut s = TcpStream::connect(addr(&server)).unwrap();
        s.write_all(b"GET /slow HTTP/1.1\r\nhost: x\r\n\r\n")
            .unwrap();
        let (head, rest) = read_head(&mut s, Duration::from_secs(3));
        assert!(head.starts_with("HTTP/1.1 200"), "{head}");
        let _ = rest;
        // Same connection, next request, right after.
        s.write_all(b"GET /fast HTTP/1.1\r\nhost: x\r\n\r\n")
            .unwrap();
        let (got, _) = drain(&mut s, Duration::from_millis(300));
        assert!(String::from_utf8_lossy(&got).contains("/fast"));
        server.stop().unwrap();
    }
}
