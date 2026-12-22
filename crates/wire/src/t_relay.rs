//! The relay against local servers: what passes, every refusal, both kinds of closing, the
//! clocks, the ceiling and stopping.

#[cfg(test)]
mod tests {
    use crate::relay::{Relay, RelayConfig, RelayLimits, Resolve, relay, start};
    use crate::testutil::until;
    use std::io::{Read, Write};
    use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};
    use std::thread;
    use std::time::{Duration, Instant};

    const WAIT: Duration = Duration::from_secs(5);

    fn quick() -> RelayLimits {
        RelayLimits {
            tunnels: 40,
            head_bytes: 1024,
            head_time: Duration::from_millis(400),
            connect: Duration::from_millis(1000),
            idle: Duration::from_millis(700),
        }
    }

    type Lines = Arc<Mutex<Vec<String>>>;

    fn config(port: u16, allow_private: bool, limits: RelayLimits) -> RelayConfig {
        RelayConfig {
            listen: "127.0.0.1:0".parse().unwrap(),
            allow: vec![("LocalHost".to_string(), port)],
            allow_private,
            limits,
            from: "127.0.0.0/8".parse().unwrap(),
        }
    }

    fn running(config: RelayConfig) -> (Relay, Lines) {
        let lines: Lines = Arc::default();
        let kept = Arc::clone(&lines);
        let relay = relay(config, move |l| kept.lock().unwrap().push(l.to_string())).unwrap();
        (relay, lines)
    }

    /// A server that gives every connection to `serve` on a thread of its own.
    fn server(serve: impl Fn(TcpStream) + Send + Sync + 'static) -> u16 {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let serve = Arc::new(serve);
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let serve = Arc::clone(&serve);
                thread::spawn(move || serve(stream));
            }
        });
        port
    }

    fn echo() -> u16 {
        server(|mut s| {
            let mut back = s.try_clone().unwrap();
            let _ = std::io::copy(&mut s, &mut back);
            let _ = back.shutdown(Shutdown::Write);
        })
    }

    fn connect(to: SocketAddr) -> TcpStream {
        let s = TcpStream::connect(to).unwrap();
        s.set_read_timeout(Some(WAIT)).unwrap();
        s.set_write_timeout(Some(WAIT)).unwrap();
        s
    }

    /// The status line and headers of the answer.
    fn answer(s: &mut TcpStream) -> String {
        let mut head = Vec::new();
        let mut byte = [0u8; 1];
        while !head.ends_with(b"\r\n\r\n") {
            if s.read(&mut byte).unwrap_or(0) == 0 {
                break;
            }
            head.push(byte[0]);
        }
        String::from_utf8_lossy(&head).into_owned()
    }

    fn ask(relay: &Relay, request: &str) -> (TcpStream, String) {
        let mut s = connect(relay.address());
        s.write_all(request.as_bytes()).unwrap();
        let head = answer(&mut s);
        (s, head)
    }

    fn tunnel(relay: &Relay, port: u16) -> TcpStream {
        let (s, head) = ask(relay, &format!("CONNECT localhost:{port} HTTP/1.1\r\n\r\n"));
        assert!(head.starts_with("HTTP/1.1 200 "), "{head}");
        s
    }

    fn rest(s: &mut TcpStream) -> Vec<u8> {
        let mut all = Vec::new();
        let _ = s.read_to_end(&mut all);
        all
    }

    #[test]
    fn l08_a_caller_from_outside_the_network_it_serves_gets_nothing() {
        let port = echo();
        let outside = RelayConfig {
            from: "172.30.0.0/16".parse().unwrap(),
            ..config(port, true, quick())
        };
        let (relay, lines) = running(outside);
        let mut s = connect(relay.address());
        let _ = s.write_all(format!("CONNECT localhost:{port} HTTP/1.1\r\n\r\n").as_bytes());
        assert_eq!(rest(&mut s), b"");
        assert!(until(WAIT, || relay.counts().strangers == 1));
        assert_eq!(relay.counts().opened, 0);
        assert!(lines.lock().unwrap()[0].contains("not on this step's network"));
        for bad in ["127.0.0.1", "10.0.0.0/0", "10.0.0.0/33", "::1/128"] {
            assert!(bad.parse::<crate::Subnet>().is_err(), "{bad}");
        }
    }

    #[test]
    fn an_allowed_name_is_passed_both_ways_and_only_names_and_counts_are_logged() {
        let port = echo();
        let (relay, lines) = running(config(port, true, quick()));
        let mut s = connect(relay.address());
        // The first bytes come with the request, before the yes.
        let request = format!(
            "CONNECT LOCALHOST:{port} HTTP/1.1\r\nproxy-authorization: canary-head\r\n\r\ncanary-early "
        );
        s.write_all(request.as_bytes()).unwrap();
        assert!(answer(&mut s).starts_with("HTTP/1.1 200 "));
        s.write_all(b"canary-body").unwrap();
        s.shutdown(Shutdown::Write).unwrap();
        assert_eq!(rest(&mut s), b"canary-early canary-body");
        assert!(until(WAIT, || relay.counts().sent == 24
            && relay.counts().open == 0));
        let counts = relay.counts();
        assert_eq!((counts.opened, counts.received), (1, 24));
        let log = lines.lock().unwrap().join("\n");
        assert!(log.contains(&format!("opened localhost:{port}")), "{log}");
        assert!(log.contains("24 bytes out, 24 bytes back"), "{log}");
        assert!(!log.contains("canary"), "{log}");
        assert_eq!(
            counts.to_string(),
            "1 opened, 0 refused, 0 not reached, 24 bytes out, 24 bytes back"
        );
    }

    #[test]
    fn each_refusal_has_its_status_and_is_counted_and_nothing_is_reached() {
        let reached = Arc::new(AtomicUsize::new(0));
        let seen = Arc::clone(&reached);
        let port = server(move |_| {
            seen.fetch_add(1, Ordering::SeqCst);
        });
        let (relay, lines) = running(config(port, true, quick()));
        let long = "a".repeat(2000);
        let cases = [
            (format!("CONNECT other.test:{port} HTTP/1.1"), "403"),
            (format!("CONNECT localhost.:{port} HTTP/1.1"), "403"),
            (format!("CONNECT 127.0.0.1:{port} HTTP/1.1"), "403"),
            (format!("CONNECT [::1]:{port} HTTP/1.1"), "403"),
            ("CONNECT localhost:1 HTTP/1.1".to_string(), "403"),
            (format!("GET http://localhost:{port}/ HTTP/1.1"), "405"),
            ("nonsense".to_string(), "400"),
            (
                format!("CONNECT localhost:{port} HTTP/1.1\r\nx: {long}"),
                "431",
            ),
        ];
        for (request, status) in cases {
            let (mut s, head) = ask(&relay, &format!("{request}\r\n\r\n"));
            assert!(
                head.starts_with(&format!("HTTP/1.1 {status} ")),
                "{request:.60}: {head}"
            );
            assert!(!rest(&mut s).is_empty(), "plain words follow");
        }
        let c = relay.counts();
        assert_eq!(
            (c.host, c.address, c.port, c.method, c.bad_request, c.opened),
            (2, 2, 1, 1, 2, 0)
        );
        assert_eq!(reached.load(Ordering::SeqCst), 0);
        assert!(
            lines
                .lock()
                .unwrap()
                .iter()
                .all(|l| l.starts_with("relay: refused"))
        );
    }

    #[test]
    fn a_name_that_points_inside_is_refused_unless_tests_allow_it() {
        let port = echo();
        let (relay, _) = running(config(port, false, quick()));
        let (_, head) = ask(
            &relay,
            &format!("CONNECT localhost:{port} HTTP/1.1\r\n\r\n"),
        );
        assert!(head.starts_with("HTTP/1.1 403 "), "{head}");
        assert_eq!(relay.counts().private, 1);
    }

    fn scripted(answers: Vec<&'static str>, asked: Arc<AtomicUsize>) -> Resolve {
        Arc::new(move |_, port| {
            let n = asked.fetch_add(1, Ordering::SeqCst);
            let ips = answers[n.min(answers.len() - 1)];
            Ok(ips
                .split(' ')
                .map(|ip| SocketAddr::new(ip.parse().unwrap(), port))
                .collect())
        })
    }

    #[test]
    fn one_inside_address_among_public_ones_refuses_the_name() {
        for answers in [
            "10.0.0.7",
            "169.254.169.254",
            "fe80::1",
            "93.184.216.34 127.0.0.1",
        ] {
            let asked = Arc::default();
            let relay = start(
                config(443, false, quick()),
                scripted(vec![answers], asked),
                Arc::new(|_| {}),
            )
            .unwrap();
            let (_, head) = ask(&relay, "CONNECT localhost:443 HTTP/1.1\r\n\r\n");
            assert!(head.starts_with("HTTP/1.1 403 "), "{answers}: {head}");
        }
    }

    #[test]
    fn the_address_that_was_looked_up_is_the_one_connected_to_and_it_is_looked_up_once() {
        let port = echo();
        let asked: Arc<AtomicUsize> = Arc::default();
        // A second look-up would give an address where nothing listens.
        let resolve = scripted(vec!["127.0.0.1", "127.0.0.2"], Arc::clone(&asked));
        let mut cfg = config(port, true, quick());
        cfg.allow = vec![("model.test".to_string(), port)];
        let relay = start(cfg, resolve, Arc::new(|_| {})).unwrap();
        let (mut s, head) = ask(
            &relay,
            &format!("CONNECT model.test:{port} HTTP/1.1\r\n\r\n"),
        );
        assert!(head.starts_with("HTTP/1.1 200 "), "{head}");
        s.write_all(b"hi").unwrap();
        s.shutdown(Shutdown::Write).unwrap();
        assert_eq!(rest(&mut s), b"hi");
        assert_eq!(asked.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn a_name_that_cannot_be_reached_is_said_and_counted() {
        let closed = {
            let l = TcpListener::bind("127.0.0.1:0").unwrap();
            l.local_addr().unwrap().port()
        };
        let (relay, _) = running(config(closed, true, quick()));
        let (_, head) = ask(
            &relay,
            &format!("CONNECT localhost:{closed} HTTP/1.1\r\n\r\n"),
        );
        assert!(
            head.starts_with("HTTP/1.1 502 ") || head.starts_with("HTTP/1.1 504 "),
            "{head}"
        );
        assert_eq!(relay.counts().unreachable, 1);
    }

    #[test]
    fn a_far_side_that_ends_its_sending_still_hears_the_rest() {
        let heard: Arc<Mutex<Vec<u8>>> = Arc::default();
        let kept = Arc::clone(&heard);
        let port = server(move |mut s| {
            s.write_all(b"first").unwrap();
            s.shutdown(Shutdown::Write).unwrap();
            let got = rest(&mut s);
            kept.lock().unwrap().extend(got);
        });
        let mut limits = quick();
        // Longer than the client waits: the end it sees is the far side's, not the idle clock's.
        limits.idle = WAIT * 2;
        let (relay, _) = running(config(port, true, limits));
        let mut s = tunnel(&relay, port);
        let mut first = Vec::new();
        s.read_to_end(&mut first).expect("the end was passed on");
        assert_eq!(first, b"first");
        s.write_all(b"after the end").unwrap();
        s.shutdown(Shutdown::Write).unwrap();
        assert!(until(WAIT, || *heard.lock().unwrap() == b"after the end"));
    }

    #[test]
    fn a_head_that_trickles_in_is_cut_off() {
        let (relay, _) = running(config(443, true, quick()));
        let mut s = connect(relay.address());
        let began = Instant::now();
        for byte in b"CONNECT localhost" {
            if s.write_all(&[*byte]).is_err() || began.elapsed() > Duration::from_millis(600) {
                break;
            }
            thread::sleep(Duration::from_millis(60));
        }
        assert!(until(WAIT, || relay.counts().bad_request == 1
            && relay.counts().open == 0));
        assert!(began.elapsed() < WAIT);
        let head = answer(&mut s);
        assert!(head.starts_with("HTTP/1.1 408 "), "{head}");
    }

    #[test]
    fn a_head_of_exactly_the_longest_size_passes_and_one_byte_more_does_not() {
        let port = echo();
        let mut limits = quick();
        // Not a multiple of what is read at a time, so the end of the head comes with more.
        limits.head_bytes = 1000;
        let (relay, _) = running(config(port, true, limits));
        for (size, status) in [(1000, "200"), (1001, "431")] {
            let start = format!("CONNECT localhost:{port} HTTP/1.1\r\nx: ");
            let filler = "a".repeat(size - start.len() - 4);
            let (_, head) = ask(&relay, &format!("{start}{filler}\r\n\r\n"));
            assert!(
                head.starts_with(&format!("HTTP/1.1 {status} ")),
                "{size}: {head}"
            );
        }
    }

    #[test]
    fn a_side_that_keeps_sending_but_never_reads_is_still_ended() {
        let port = server(|mut s| {
            let mut from = s.try_clone().unwrap();
            thread::spawn(move || rest(&mut from));
            let piece = [7u8; 65536];
            while s.write_all(&piece).is_ok() {}
        });
        let (relay, _) = running(config(port, true, quick()));
        let mut s = tunnel(&relay, port);
        // Its own bytes keep the tunnel from looking silent.
        assert!(until(WAIT, || {
            let _ = s.write_all(b".");
            thread::sleep(Duration::from_millis(50));
            relay.counts().opened == 1 && relay.counts().open == 0
        }));
    }

    /// An address that takes a connection request and never answers it: a full waiting line.
    #[cfg(target_os = "linux")]
    #[test]
    fn an_address_that_never_answers_leaves_time_for_the_next_one() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let _in = runtime.enter();
        let socket = tokio::net::TcpSocket::new_v4().unwrap();
        socket.bind("127.0.0.1:0".parse().unwrap()).unwrap();
        let full = socket.listen(0).unwrap();
        let dead = full.local_addr().unwrap();
        let waiting: Vec<TcpStream> = (0..4)
            .map_while(|_| TcpStream::connect_timeout(&dead, Duration::from_millis(100)).ok())
            .collect();
        assert!(waiting.len() < 4, "the line never filled");
        let live = SocketAddr::new(dead.ip(), echo());
        let resolve: Resolve = Arc::new(move |_, _| Ok(vec![dead, live]));
        let relay = start(config(443, true, quick()), resolve, Arc::new(|_| {})).unwrap();
        let (_, head) = ask(&relay, "CONNECT localhost:443 HTTP/1.1\r\n\r\n");
        assert!(head.starts_with("HTTP/1.1 200 "), "{head}");
    }

    #[test]
    fn a_side_that_never_reads_and_a_silent_tunnel_are_ended() {
        let port = server(|mut s| {
            let piece = [7u8; 65536];
            while s.write_all(&piece).is_ok() {}
        });
        let (relay, _) = running(config(port, true, quick()));
        let _never_reads = tunnel(&relay, port);
        assert!(until(WAIT, || relay.counts().opened == 1
            && relay.counts().open == 0));

        let port = server(|mut s| {
            let _ = rest(&mut s);
        });
        let (relay, _) = running(config(port, true, quick()));
        let mut silent = tunnel(&relay, port);
        assert!(rest(&mut silent).is_empty());
        assert!(until(WAIT, || relay.counts().open == 0));
    }

    #[test]
    fn many_tunnels_work_at_once_and_one_past_the_ceiling_is_refused() {
        let port = echo();
        let mut limits = quick();
        limits.idle = WAIT;
        let (relay, _) = running(config(port, true, limits));
        let mut all: Vec<TcpStream> = (0..limits.tunnels).map(|_| tunnel(&relay, port)).collect();
        for (i, s) in all.iter_mut().enumerate() {
            s.write_all(&[i as u8; 100]).unwrap();
        }
        for (i, s) in all.iter_mut().enumerate() {
            let mut back = [0u8; 100];
            s.read_exact(&mut back).unwrap();
            assert_eq!(back, [i as u8; 100]);
        }
        let mut extra = connect(relay.address());
        assert!(answer(&mut extra).starts_with("HTTP/1.1 503 "));
        assert_eq!(relay.counts().busy, 1);
        drop(all);
        assert!(until(WAIT, || relay.counts().open == 0));
        tunnel(&relay, port);
    }

    #[test]
    fn stopping_ends_open_tunnels_and_takes_no_new_one() {
        let port = echo();
        let mut limits = quick();
        limits.idle = Duration::from_secs(60);
        limits.head_time = Duration::from_secs(60);
        let (relay, lines) = running(config(port, true, limits));
        let at = relay.address();
        let mut open = tunnel(&relay, port);
        let mut half_asked = connect(at);
        half_asked.write_all(b"CONNECT ").unwrap();
        let began = Instant::now();
        let counts = relay.stop();
        assert_eq!((counts.opened, counts.open), (1, 0));
        assert!(began.elapsed() < Duration::from_secs(3));
        assert!(rest(&mut open).is_empty());
        assert!(rest(&mut half_asked).is_empty());
        assert!(TcpStream::connect_timeout(&at, Duration::from_millis(300)).is_err());
        assert!(
            lines
                .lock()
                .unwrap()
                .iter()
                .any(|l| l.contains("closed localhost"))
        );
    }

    #[test]
    fn the_list_takes_names_only() {
        for (host, port) in [("127.0.0.1", 443), ("::1", 443), ("", 443), ("a.test", 0)] {
            let mut cfg = config(443, false, quick());
            cfg.allow = vec![(host.to_string(), port)];
            assert!(relay(cfg, |_| {}).is_err(), "{host}:{port}");
        }
    }
}
