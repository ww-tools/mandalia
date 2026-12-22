//! Secure-connection tests: a local HTTPS server with a throw-away root, a wrong name, an unknown
//! root and a stalled upstream.

#[cfg(test)]
mod tests {
    use crate::testutil::*;
    use crate::{Client, Outgoing, Target, WireError};
    use std::net::TcpListener;
    use std::time::{Duration, Instant};

    fn trusting(root: &Pki) -> Client {
        Client::with_root(quick_client(), root.root_der.clone()).unwrap()
    }

    #[test]
    fn https_works_against_a_local_server_whose_root_the_client_was_given() {
        let pki = pki(&["localhost"]);
        let server = tls_server(&pki);
        let reply = trusting(&pki)
            .send(&Target::https("localhost", server.port), Outgoing::get("/"))
            .unwrap();
        assert_eq!(reply.status, 200);
        assert_eq!(reply.body, b"hi");
    }

    #[test]
    fn a_certificate_for_another_name_is_refused() {
        let pki = pki(&["not-this-host.example"]);
        let server = tls_server(&pki);
        let err = trusting(&pki)
            .send(&Target::https("localhost", server.port), Outgoing::get("/"))
            .unwrap_err();
        assert!(matches!(err, WireError::Tls(_)), "{err}");
        assert!(err.to_string().contains("different website name"), "{err}");
    }

    #[test]
    fn a_certificate_from_an_unknown_root_is_refused() {
        let server_side = pki(&["localhost"]);
        let other = pki(&["localhost"]);
        let server = tls_server(&server_side);
        let err = trusting(&other)
            .send(&Target::https("localhost", server.port), Outgoing::get("/"))
            .unwrap_err();
        assert!(matches!(err, WireError::Tls(_)), "{err}");
        assert!(
            err.to_string().contains("could not prove who it is"),
            "{err}"
        );
    }

    #[test]
    fn an_expired_certificate_is_refused_and_the_words_are_plain() {
        let pki = pki_between(&["localhost"], 2001, 2002);
        let server = tls_server(&pki);
        let err = trusting(&pki)
            .send(&Target::https("localhost", server.port), Outgoing::get("/"))
            .unwrap_err();
        assert!(matches!(err, WireError::Tls(_)), "{err}");
        assert!(err.to_string().contains("run out of date"), "{err}");
    }

    #[test]
    fn a_certificate_that_is_not_valid_yet_is_refused() {
        let pki = pki_between(&["localhost"], 2800, 2801);
        let server = tls_server(&pki);
        let err = trusting(&pki)
            .send(&Target::https("localhost", server.port), Outgoing::get("/"))
            .unwrap_err();
        assert!(matches!(err, WireError::Tls(_)), "{err}");
        assert!(err.to_string().contains("not valid yet"), "{err}");
    }

    #[test]
    fn a_self_signed_server_certificate_is_refused_even_when_a_root_is_trusted() {
        use rcgen::{CertificateParams, KeyPair};
        let trusted = pki(&["localhost"]);
        let key = KeyPair::generate().unwrap();
        let cert = CertificateParams::new(vec!["localhost".to_string()])
            .unwrap()
            .self_signed(&key)
            .unwrap();
        let rogue = Pki {
            root_der: cert.der().to_vec(),
            leaf: cert.der().clone(),
            key: key.serialize_der(),
        };
        let server = tls_server(&rogue);
        let err = trusting(&trusted)
            .send(&Target::https("localhost", server.port), Outgoing::get("/"))
            .unwrap_err();
        assert!(matches!(err, WireError::Tls(_)), "{err}");
        assert!(
            err.to_string().contains("could not prove who it is"),
            "{err}"
        );
    }

    #[test]
    fn a_server_that_accepts_and_never_finishes_the_handshake_ends_at_the_total_timeout() {
        let silent = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = silent.local_addr().unwrap().port();
        let began = Instant::now();
        let err = client()
            .send(&Target::https("localhost", port), Outgoing::get("/"))
            .unwrap_err();
        assert!(matches!(err, WireError::Timeout(_)), "{err}");
        assert!(began.elapsed() < Duration::from_millis(2500));
    }

    #[test]
    fn the_bundled_roots_do_not_trust_a_throw_away_certificate() {
        let pki = pki(&["localhost"]);
        let server = tls_server(&pki);
        let err = client()
            .send(&Target::https("localhost", server.port), Outgoing::get("/"))
            .unwrap_err();
        assert!(matches!(err, WireError::Tls(_)), "{err}");
        assert!(err.to_string().contains("does not trust"), "{err}");
    }

    #[test]
    fn plain_text_to_a_secure_port_and_secure_to_a_plain_port_both_fail_cleanly() {
        let pki = pki(&["localhost"]);
        let server = tls_server(&pki);
        let plain =
            trusting(&pki).send(&Target::http("localhost", server.port), Outgoing::get("/"));
        assert!(plain.is_err());
        let open = super::super::testutil::start(quick(), echo);
        let port = addr(&open).port();
        let secure = trusting(&pki).send(&Target::https("localhost", port), Outgoing::get("/"));
        assert!(secure.is_err());
        open.stop().unwrap();
    }

    #[test]
    fn the_total_timeout_fires_on_an_upstream_that_accepts_and_never_answers() {
        let stalled = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = stalled.local_addr().unwrap().port();
        let began = Instant::now();
        let err = client()
            .send(&Target::http("127.0.0.1", port), Outgoing::get("/"))
            .unwrap_err();
        assert!(matches!(err, WireError::Timeout(_)), "{err}");
        let took = began.elapsed();
        assert!(
            took >= Duration::from_millis(700) && took < Duration::from_millis(2500),
            "{took:?}"
        );
        // Same for opening a stream: the start of the answer never comes.
        let err = client()
            .open(&Target::http("127.0.0.1", port), Outgoing::get("/"))
            .unwrap_err();
        assert!(matches!(err, WireError::Timeout(_)), "{err}");
        drop(stalled);
    }

    #[test]
    fn a_stream_that_goes_silent_ends_with_a_timeout_error() {
        use std::io::Write;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let t = std::thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            let _ = read_head(&mut s, Duration::from_secs(1));
            let _ = s.write_all(b"HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ntransfer-encoding: chunked\r\n\r\n3\r\nhi\n\r\n");
            std::thread::sleep(Duration::from_millis(1500));
        });
        let mut reply = client()
            .open(&Target::http("127.0.0.1", port), Outgoing::get("/"))
            .unwrap();
        assert_eq!(reply.next_line().unwrap().as_deref(), Some("hi"));
        let err = reply.next_line().unwrap_err();
        assert!(matches!(err, WireError::Timeout(_)), "{err}");
        t.join().unwrap();
    }
}
