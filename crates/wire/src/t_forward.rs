//! Forwarding tests: a plain relay, and a protocol upgrade echoed both ways.

#[cfg(test)]
mod tests {
    use crate::testutil::*;
    use crate::{Body, Outgoing, Request, Response, Target, Upstream};
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::sync::mpsc;
    use std::time::Duration;

    fn relay_to(
        target: Target,
        path: &'static str,
    ) -> impl Fn(Request) -> Response + Send + Sync + 'static {
        move |r: Request| {
            let up = Upstream::relay(&r, target.clone(), path, Duration::from_millis(500));
            Response {
                status: 200,
                headers: Default::default(),
                body: Body::Forward(up),
            }
        }
    }

    /// An upstream that answers 101 to anything and then echoes bytes until the peer closes.
    fn echo_upstream() -> (u16, mpsc::Receiver<String>, std::thread::JoinHandle<()>) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let (tx, rx) = mpsc::channel();
        let t = std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let (head, rest) = read_head(&mut s, Duration::from_secs(2));
            let _ = tx.send(head);
            s.write_all(
                b"HTTP/1.1 101 Switching Protocols\r\nconnection: Upgrade\r\nupgrade: echo\r\n\r\n",
            )
            .unwrap();
            if !rest.is_empty() {
                s.write_all(&rest).unwrap();
            }
            let mut buf = [0u8; 256];
            while let Ok(n) = s.read(&mut buf) {
                if n == 0 || s.write_all(&buf[..n]).is_err() {
                    break;
                }
            }
            let _ = tx.send("upstream saw the end".to_string());
        });
        (port, rx, t)
    }

    #[test]
    fn forward_relays_a_plain_request_and_its_answer() {
        let upstream = start(quick(), echo);
        let front = start(
            quick(),
            relay_to(
                Target::http("127.0.0.1", addr(&upstream).port()),
                "/inner/path",
            ),
        );
        let mut out = Outgoing::post_json("/outer?z=9", "{}");
        out.headers.add("cookie", "session=abc");
        let reply = client()
            .send(&Target::http("127.0.0.1", addr(&front).port()), out)
            .unwrap();
        assert_eq!(reply.status, 200);
        let text = String::from_utf8_lossy(&reply.body);
        assert!(text.starts_with("POST /inner/path q=z=9"), "{text}");
        assert!(text.contains("cookie: session=abc"));
        assert_eq!(reply.headers.get_all("set-cookie").count(), 2);
        front.stop().unwrap();
        upstream.stop().unwrap();
    }

    #[test]
    fn forward_to_nothing_is_502_and_to_a_stalled_upstream_is_504() {
        let dead = {
            let l = TcpListener::bind("127.0.0.1:0").unwrap();
            l.local_addr().unwrap().port()
        };
        let front = start(quick(), relay_to(Target::http("127.0.0.1", dead), "/"));
        let c = client();
        let t = Target::http("127.0.0.1", addr(&front).port());
        assert_eq!(c.send(&t, Outgoing::get("/")).unwrap().status, 502);
        front.stop().unwrap();
        let stalled = TcpListener::bind("127.0.0.1:0").unwrap();
        let front = start(
            quick(),
            relay_to(
                Target::http("127.0.0.1", stalled.local_addr().unwrap().port()),
                "/",
            ),
        );
        let reply = c
            .send(
                &Target::http("127.0.0.1", addr(&front).port()),
                Outgoing::get("/"),
            )
            .unwrap();
        assert_eq!(reply.status, 504);
        front.stop().unwrap();
    }

    #[test]
    fn forward_relays_an_upgrade_and_echoes_both_ways_then_closes_both_sides() {
        let (port, seen, upstream) = echo_upstream();
        let front = start(quick(), relay_to(Target::http("127.0.0.1", port), "/ws"));
        let mut s = TcpStream::connect(addr(&front)).unwrap();
        s.write_all(b"GET /apps/x/ws HTTP/1.1\r\nhost: kernel\r\nconnection: Upgrade\r\nupgrade: echo\r\ncookie: session=zzz\r\n\r\n").unwrap();
        let (head, _) = read_head(&mut s, Duration::from_secs(2));
        assert!(head.starts_with("HTTP/1.1 101"), "{head}");
        assert!(
            head.to_ascii_lowercase().contains("upgrade: echo"),
            "{head}"
        );
        let upstream_head = seen.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(
            upstream_head.starts_with("GET /ws HTTP/1.1"),
            "{upstream_head}"
        );
        assert!(
            upstream_head.to_ascii_lowercase().contains("upgrade: echo"),
            "{upstream_head}"
        );
        assert!(upstream_head.contains("session=zzz"));
        for word in ["one", "two two", "three"] {
            s.write_all(word.as_bytes()).unwrap();
            let mut got = Vec::new();
            let mut buf = [0u8; 64];
            s.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
            while got.len() < word.len() {
                let n = s.read(&mut buf).unwrap();
                assert!(n > 0, "closed early");
                got.extend_from_slice(&buf[..n]);
            }
            assert_eq!(got, word.as_bytes());
        }
        assert!(until(Duration::from_secs(1), || front.open_connections() == 1));
        drop(s);
        assert_eq!(
            seen.recv_timeout(Duration::from_secs(2)).unwrap(),
            "upstream saw the end"
        );
        assert!(until(Duration::from_secs(2), || front.open_connections() == 0));
        upstream.join().unwrap();
        front.stop().unwrap();
    }

    #[test]
    fn stop_closes_a_tunnel_that_is_still_open() {
        let (port, _seen, upstream) = echo_upstream();
        let front = start(quick(), relay_to(Target::http("127.0.0.1", port), "/ws"));
        let mut s = TcpStream::connect(addr(&front)).unwrap();
        s.write_all(b"GET /ws HTTP/1.1\r\nhost: k\r\nconnection: Upgrade\r\nupgrade: echo\r\n\r\n")
            .unwrap();
        let (head, _) = read_head(&mut s, Duration::from_secs(2));
        assert!(head.starts_with("HTTP/1.1 101"));
        let began = std::time::Instant::now();
        front.stop().unwrap();
        assert!(
            began.elapsed() < Duration::from_millis(350),
            "stop waited for the tunnel: {:?}",
            began.elapsed()
        );
        let (_, closed) = drain(&mut s, Duration::from_secs(2));
        assert!(closed, "the client side of the tunnel must be closed");
        upstream.join().unwrap();
    }
}
