//! Helpers shared by the loopback tests. Everything here is offline and uses short limits so
//! that no test waits longer than it must.

use crate::{
    Bound, Client, ClientLimits, Handler, Limits, Listen, Request, Response, Server, serve,
};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Small limits with short clocks.
pub(crate) fn quick() -> Limits {
    Limits {
        header_bytes: 8192,
        body_bytes: 1024,
        connections: 8,
        workers: 4,
        read: Duration::from_millis(300),
        write: Duration::from_millis(500),
        idle: Duration::from_millis(600),
    }
}

/// Short client clocks.
pub(crate) fn quick_client() -> ClientLimits {
    ClientLimits {
        connect: Duration::from_millis(500),
        total: Duration::from_millis(800),
        response_bytes: 4096,
        stream_idle: Duration::from_millis(800),
    }
}

pub(crate) fn client() -> Client {
    Client::new(quick_client()).expect("client")
}

pub(crate) fn loopback() -> Listen {
    Listen::Tcp("127.0.0.1:0".parse().expect("addr"))
}

pub(crate) fn start(limits: Limits, handler: impl Handler) -> Server {
    serve(loopback(), limits, Arc::new(handler)).expect("serve")
}

pub(crate) fn addr(server: &Server) -> SocketAddr {
    match server.address() {
        Bound::Tcp(a) => a,
        #[cfg(unix)]
        Bound::Unix(p) => panic!("not a tcp server: {}", p.display()),
        #[cfg(windows)]
        Bound::Pipe(p) => panic!("not a tcp server: {p}"),
    }
}

/// Answers every request with a text that shows what the server saw.
pub(crate) fn echo(request: Request) -> Response {
    let mut seen = format!(
        "{} {} q={} peer_local={}\n",
        request.method.as_str(),
        request.path,
        request.query,
        request.peer.is_local()
    );
    for (n, v) in request.headers.iter() {
        if n.starts_with("x-") || n == "cookie" || n == "last-event-id" || n == "idempotency-key" {
            seen.push_str(&format!("{n}: {v}\n"));
        }
    }
    seen.push_str(&format!("body={}", String::from_utf8_lossy(&request.body)));
    let mut r = Response::bytes(200, "text/plain", seen);
    r.headers.add("set-cookie", "a=1; HttpOnly");
    r.headers.add("set-cookie", "b=2; HttpOnly");
    r
}

/// Writes `bytes`, optionally closes the writing side, then reads until the other side closes or
/// `wait` passes. Returns what came back and whether the other side closed.
pub(crate) fn raw(
    addr: SocketAddr,
    bytes: &[u8],
    half_close: bool,
    wait: Duration,
) -> (Vec<u8>, bool) {
    let mut s = TcpStream::connect(addr).expect("connect");
    let _ = s.write_all(bytes);
    if half_close {
        let _ = s.shutdown(std::net::Shutdown::Write);
    }
    drain(&mut s, wait)
}

/// Reads until end of stream or `wait`. The flag says the other side closed.
pub(crate) fn drain(s: &mut TcpStream, wait: Duration) -> (Vec<u8>, bool) {
    let end = Instant::now() + wait;
    let mut out = Vec::new();
    let mut buf = [0u8; 4096];
    loop {
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return (out, false);
        }
        let _ = s.set_read_timeout(Some(left));
        match s.read(&mut buf) {
            Ok(0) => return (out, true),
            Ok(n) => out.extend_from_slice(&buf[..n]),
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) =>
            {
                return (out, false);
            }
            Err(_) => return (out, true),
        }
    }
}

/// Reads until the end of the head (a blank line). Returns the head text and what followed it.
pub(crate) fn read_head(s: &mut TcpStream, wait: Duration) -> (String, Vec<u8>) {
    let end = Instant::now() + wait;
    let mut got = Vec::new();
    let mut buf = [0u8; 1024];
    while Instant::now() < end {
        let _ = s.set_read_timeout(Some(Duration::from_millis(100)));
        match s.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => got.extend_from_slice(&buf[..n]),
            Err(_) => {}
        }
        if let Some(at) = got.windows(4).position(|w| w == b"\r\n\r\n") {
            let rest = got.split_off(at + 4);
            return (String::from_utf8_lossy(&got).into_owned(), rest);
        }
    }
    (String::from_utf8_lossy(&got).into_owned(), Vec::new())
}

/// Polls until `f` is true or `wait` passes.
pub(crate) fn until(wait: Duration, mut f: impl FnMut() -> bool) -> bool {
    let end = Instant::now() + wait;
    loop {
        if f() {
            return true;
        }
        if Instant::now() >= end {
            return false;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

pub(crate) fn status_of(raw: &[u8]) -> Option<u16> {
    let text = String::from_utf8_lossy(raw);
    text.strip_prefix("HTTP/1.1 ")?.get(..3)?.parse().ok()
}

#[cfg(unix)]
pub(crate) fn temp_socket(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("wire-test-{}-{name}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    dir.join("s.sock")
}

/// One throw-away certificate authority and a server certificate it signed for `names`.
pub(crate) struct Pki {
    pub(crate) root_der: Vec<u8>,
    pub(crate) leaf: rustls::pki_types::CertificateDer<'static>,
    pub(crate) key: Vec<u8>,
}

pub(crate) fn pki(names: &[&str]) -> Pki {
    use rcgen::{BasicConstraints, CertificateParams, IsCa, Issuer, KeyPair};
    let ca_key = KeyPair::generate().expect("ca key");
    let mut ca_params = CertificateParams::new(Vec::<String>::new()).expect("ca params");
    ca_params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    let ca = ca_params.self_signed(&ca_key).expect("ca cert");
    let issuer = Issuer::new(ca_params, ca_key);
    let leaf_key = KeyPair::generate().expect("leaf key");
    let params = CertificateParams::new(names.iter().map(|n| n.to_string()).collect::<Vec<_>>())
        .expect("leaf params");
    let leaf = params.signed_by(&leaf_key, &issuer).expect("leaf cert");
    Pki {
        root_der: ca.der().to_vec(),
        leaf: leaf.der().clone(),
        key: leaf_key.serialize_der(),
    }
}

/// Like [`pki`] but the server certificate is valid only between the two given years.
pub(crate) fn pki_between(names: &[&str], from_year: i32, to_year: i32) -> Pki {
    use rcgen::{BasicConstraints, CertificateParams, IsCa, Issuer, KeyPair, date_time_ymd};
    let ca_key = KeyPair::generate().expect("ca key");
    let mut ca_params = CertificateParams::new(Vec::<String>::new()).expect("ca params");
    ca_params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    ca_params.not_before = date_time_ymd(2000, 1, 1);
    ca_params.not_after = date_time_ymd(2900, 1, 1);
    let ca = ca_params.self_signed(&ca_key).expect("ca cert");
    let issuer = Issuer::new(ca_params, ca_key);
    let leaf_key = KeyPair::generate().expect("leaf key");
    let mut params =
        CertificateParams::new(names.iter().map(|n| n.to_string()).collect::<Vec<_>>())
            .expect("leaf params");
    params.not_before = date_time_ymd(from_year, 1, 1);
    params.not_after = date_time_ymd(to_year, 1, 1);
    let leaf = params.signed_by(&leaf_key, &issuer).expect("leaf cert");
    Pki {
        root_der: ca.der().to_vec(),
        leaf: leaf.der().clone(),
        key: leaf_key.serialize_der(),
    }
}

/// A tiny HTTPS server: answers every request with "hi" and closes. Stops when dropped.
pub(crate) struct TlsServer {
    pub(crate) port: u16,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for TlsServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

pub(crate) fn tls_server(pki: &Pki) -> TlsServer {
    use rustls::pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer};
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(pki.key.clone()));
    let config = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .expect("versions")
        .with_no_client_auth()
        .with_single_cert(vec![pki.leaf.clone()], key)
        .expect("server cert");
    let config = Arc::new(config);
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    listener.set_nonblocking(true).expect("nonblocking");
    let port = listener.local_addr().expect("addr").port();
    let stop = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&stop);
    let thread = std::thread::spawn(move || {
        while !flag.load(Ordering::Acquire) {
            let Ok((tcp, _)) = listener.accept() else {
                std::thread::sleep(Duration::from_millis(5));
                continue;
            };
            let _ = tcp.set_nonblocking(false);
            let _ = tcp.set_read_timeout(Some(Duration::from_secs(2)));
            let Ok(conn) = rustls::ServerConnection::new(Arc::clone(&config)) else {
                continue;
            };
            let mut tls = rustls::StreamOwned::new(conn, tcp);
            let mut head = Vec::new();
            let mut buf = [0u8; 512];
            while !head.windows(4).any(|w| w == b"\r\n\r\n") {
                match tls.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => head.extend_from_slice(&buf[..n]),
                }
            }
            if head.is_empty() {
                continue;
            }
            let _ = tls
                .write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\nconnection: close\r\n\r\nhi");
            tls.conn.send_close_notify();
            let _ = tls.flush();
        }
    });
    TlsServer {
        port,
        stop,
        thread: Some(thread),
    }
}
