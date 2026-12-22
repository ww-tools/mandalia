//! A property test: whatever bytes arrive, the server does not panic, does not hold a connection
//! past its clocks, and leaks no slot.

#[cfg(test)]
mod tests {
    use crate::testutil::*;
    use crate::{Limits, Request, Response};
    use proptest::prelude::*;
    use std::time::{Duration, Instant};

    fn tight() -> Limits {
        Limits {
            header_bytes: 8192,
            body_bytes: 512,
            connections: 6,
            workers: 3,
            read: Duration::from_millis(120),
            write: Duration::from_millis(300),
            idle: Duration::from_millis(200),
        }
    }

    /// Bytes that are sometimes pure noise and sometimes a plausible start of a request.
    fn wild() -> impl Strategy<Value = Vec<u8>> {
        let noise = proptest::collection::vec(any::<u8>(), 0..3000);
        let heads = prop_oneof![
            Just(b"GET / HTTP/1.1\r\nhost: x\r\n".to_vec()),
            Just(b"POST /a HTTP/1.1\r\nhost: x\r\ncontent-length: 40\r\n\r\n".to_vec()),
            Just(b"POST /a HTTP/1.1\r\nhost: x\r\ntransfer-encoding: chunked\r\n\r\n".to_vec()),
            Just(
                b"GET /a HTTP/1.1\r\nhost: x\r\nupgrade: x\r\nconnection: upgrade\r\n\r\n".to_vec()
            ),
            Just(Vec::new()),
        ];
        (heads, noise, any::<bool>()).prop_map(|(mut head, tail, keep)| {
            head.extend(tail);
            if keep {
                head
            } else {
                head.into_iter().take(40).collect()
            }
        })
    }

    #[test]
    fn arbitrary_bytes_never_panic_hang_or_leak_a_connection_slot() {
        let handler = |r: Request| Response::bytes(200, "text/plain", r.body);
        let server = start(tight(), handler);
        let a = addr(&server);
        let config = ProptestConfig {
            cases: 48,
            failure_persistence: None,
            ..ProptestConfig::default()
        };
        let mut runner = proptest::test_runner::TestRunner::new(config);
        let outcome = runner.run(&(wild(), any::<bool>()), |(bytes, half_close)| {
            let began = Instant::now();
            // The other side must close within its clocks (idle or read) plus slack; never later.
            let (_, closed) = raw(a, &bytes, half_close, Duration::from_millis(1500));
            prop_assert!(closed, "the server kept a connection open past its clocks");
            prop_assert!(began.elapsed() < Duration::from_millis(1500));
            prop_assert!(
                until(Duration::from_millis(1500), || server.open_connections()
                    == 0),
                "a connection slot leaked"
            );
            prop_assert_eq!(server.internal_panics(), 0);
            Ok(())
        });
        if let Err(e) = outcome {
            panic!("{e}");
        }
        assert_eq!(server.busy_workers(), 0);
        assert_eq!(server.internal_panics(), 0);
        // After all that abuse the server still answers a real request.
        let reply = client()
            .send(
                &crate::Target::http("127.0.0.1", a.port()),
                crate::Outgoing::get("/"),
            )
            .unwrap();
        assert_eq!(reply.status, 200);
        server.stop().unwrap();
    }
}
