//! The wizard's server before any page is served: where it listens, how much
//! it takes, and that it stops cleanly. Setup's own limits, on top of `wire`'s.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use setup::wizard;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

/// Sends raw bytes and returns the first line of the answer.
fn status_line(port: u16, request: &[u8]) -> String {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    // Longer than the five seconds the door holds a request while no wizard is plugged in.
    stream
        .set_read_timeout(Some(Duration::from_secs(15)))
        .unwrap();
    stream.write_all(request).unwrap();
    let mut seen = Vec::new();
    let mut buffer = [0u8; 256];
    while !seen.windows(2).any(|w| w == b"\r\n") {
        match stream.read(&mut buffer) {
            Ok(0) | Err(_) => break,
            Ok(n) => seen.extend_from_slice(&buffer[..n]),
        }
    }
    String::from_utf8_lossy(&seen)
        .lines()
        .next()
        .unwrap_or_default()
        .to_string()
}

#[test]
fn the_wizard_listens_on_the_loopback_address_only() {
    let (server, port) = wizard::bind().unwrap();
    // Reached by the loopback address.
    let line = status_line(port, b"GET / HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n");
    assert!(line.contains("503"), "{line}");
    // Not reached by any other address this computer has.
    for other in other_addresses() {
        assert!(
            TcpStream::connect_timeout(
                &std::net::SocketAddr::new(other, port),
                Duration::from_millis(500)
            )
            .is_err(),
            "{other} reached the wizard"
        );
    }
    server.stop().unwrap();
}

/// Addresses of this computer other than the loopback one, found without
/// asking the network: connecting a datagram socket sends nothing.
fn other_addresses() -> Vec<std::net::IpAddr> {
    let Ok(socket) = std::net::UdpSocket::bind("0.0.0.0:0") else {
        return Vec::new();
    };
    if socket.connect("192.0.2.1:9").is_err() {
        return Vec::new();
    }
    socket
        .local_addr()
        .map(|a| a.ip())
        .into_iter()
        .filter(|ip| !ip.is_loopback() && !ip.is_unspecified())
        .collect()
}

#[test]
fn a_body_over_the_cap_is_refused_before_anything_reads_it() {
    let (server, port) = wizard::bind().unwrap();
    let head = "POST /api/answers HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: 70000\r\n\r\n";
    let line = status_line(port, head.as_bytes());
    assert!(line.contains("413"), "{line}");
    server.stop().unwrap();
}

#[test]
fn too_many_open_connections_get_a_refusal_not_a_slow_wizard() {
    let (server, port) = wizard::bind().unwrap();
    // Open connections that say nothing, past the ceiling.
    let held: Vec<TcpStream> = (0..80)
        .filter_map(|_| TcpStream::connect(("127.0.0.1", port)).ok())
        .collect();
    std::thread::sleep(Duration::from_millis(300));
    let line = status_line(port, b"GET / HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n");
    assert!(line.contains("503"), "{line}");
    drop(held);
    server.stop().unwrap();
}

#[test]
fn stopping_ends_the_server_even_with_a_connection_left_open() {
    let (server, port) = wizard::bind().unwrap();
    let idle = TcpStream::connect(("127.0.0.1", port)).unwrap();
    let mut half = TcpStream::connect(("127.0.0.1", port)).unwrap();
    half.write_all(b"POST /api/run HTTP/1.1\r\nHost: 127.0.0.1\r\n")
        .unwrap();
    let started = Instant::now();
    server.stop().unwrap();
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "stop took {:?}",
        started.elapsed()
    );
    // Nothing listens any more.
    assert!(TcpStream::connect(("127.0.0.1", port)).is_err());
    drop(idle);
}
