//! The plain types that cross the crate boundary. None of them mentions hyper, tokio or rustls.

use std::net::SocketAddr;
#[cfg(unix)]
use std::path::PathBuf;
use std::sync::mpsc::Receiver;
use std::time::Duration;

/// An HTTP method.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Method {
    Get,
    Head,
    Post,
    Put,
    Patch,
    Delete,
    Options,
    /// Any other token, as sent.
    Other(String),
}

impl Method {
    /// The method as written on the wire.
    pub fn as_str(&self) -> &str {
        match self {
            Self::Get => "GET",
            Self::Head => "HEAD",
            Self::Post => "POST",
            Self::Put => "PUT",
            Self::Patch => "PATCH",
            Self::Delete => "DELETE",
            Self::Options => "OPTIONS",
            Self::Other(s) => s,
        }
    }

    /// Reads a method token; known names are matched exactly (methods are case sensitive).
    pub fn parse(token: &str) -> Self {
        match token {
            "GET" => Self::Get,
            "HEAD" => Self::Head,
            "POST" => Self::Post,
            "PUT" => Self::Put,
            "PATCH" => Self::Patch,
            "DELETE" => Self::Delete,
            "OPTIONS" => Self::Options,
            other => Self::Other(other.to_string()),
        }
    }
}

/// Header lines in order. Names compare without regard to case; a name may repeat.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Headers(Vec<(String, String)>);

impl Headers {
    /// An empty list.
    pub fn new() -> Self {
        Self::default()
    }

    /// The first value of `name`.
    pub fn get(&self, name: &str) -> Option<&str> {
        self.0
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    /// Every value of `name`, in order.
    pub fn get_all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a str> + 'a {
        self.0
            .iter()
            .filter(move |(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    /// Adds a line, keeping any earlier lines of the same name.
    pub fn add(&mut self, name: impl Into<String>, value: impl Into<String>) {
        self.0.push((name.into(), value.into()));
    }

    /// Replaces every line of `name` with one line.
    pub fn set(&mut self, name: &str, value: impl Into<String>) {
        self.remove(name);
        self.0.push((name.to_string(), value.into()));
    }

    /// Removes every line of `name`.
    pub fn remove(&mut self, name: &str) {
        self.0.retain(|(n, _)| !n.eq_ignore_ascii_case(name));
    }

    /// All lines.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &str)> {
        self.0.iter().map(|(n, v)| (n.as_str(), v.as_str()))
    }

    /// How many lines.
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// True when there are none.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Builder form of [`Headers::add`].
    #[must_use]
    pub fn with(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.add(name, value);
        self
    }
}

/// Who sent a request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Peer {
    /// A network peer.
    Tcp(SocketAddr),
    /// A peer on a local socket or pipe (the computer itself).
    Local,
}

impl Peer {
    #[cfg(test)]
    /// True for a loopback address or a local socket.
    pub(crate) fn is_local(&self) -> bool {
        match self {
            Self::Tcp(a) => a.ip().to_canonical().is_loopback(),
            Self::Local => true,
        }
    }
}

/// One request, whole. The body is already read and within the limit; for
/// [`Handler::admit`] it is empty, because nothing of it has been read yet.
#[derive(Clone, Debug)]
pub struct Request {
    pub method: Method,
    /// The path as sent, not decoded, with no query.
    pub path: String,
    /// The text after `?`, not decoded; empty when there is none.
    pub query: String,
    pub headers: Headers,
    pub body: Vec<u8>,
    pub peer: Peer,
}

/// What a handler answers.
#[derive(Debug)]
pub struct Response {
    pub status: u16,
    pub headers: Headers,
    pub body: Body,
}

impl Response {
    /// A whole answer from bytes.
    pub fn bytes(status: u16, content_type: &str, body: impl Into<Vec<u8>>) -> Self {
        Self {
            status,
            headers: Headers::new().with("content-type", content_type),
            body: Body::Bytes(body.into()),
        }
    }

    /// A server-sent-events answer: chunks go out as they arrive and the answer ends when the
    /// sender is dropped. When the peer goes away the sender sees a closed channel.
    pub fn stream(status: u16, content_type: &str, chunks: Receiver<Vec<u8>>) -> Self {
        Self {
            status,
            headers: Headers::new()
                .with("content-type", content_type)
                .with("cache-control", "no-store"),
            body: Body::Stream(chunks),
        }
    }
}

/// The body of an answer.
#[derive(Debug)]
pub enum Body {
    /// A whole body.
    Bytes(Vec<u8>),
    /// A body that grows; ends when the sender is dropped.
    Stream(Receiver<Vec<u8>>),
    /// Send the request on to another place and hand its answer back, upgrades included.
    /// The status and headers of the [`Response`] are then ignored.
    Forward(Upstream),
}

/// Where and what to send on, for [`Body::Forward`].
#[derive(Clone, Debug)]
pub struct Upstream {
    pub target: Target,
    pub method: Method,
    /// Path and query, as `/a/b?c=d`.
    pub path: String,
    pub headers: Headers,
    pub body: Vec<u8>,
    /// How long to wait for the other side to start answering.
    pub head_timeout: Duration,
}

impl Upstream {
    /// Relays `request` to `target` under `path` (with its query). Headers that only concern the
    /// first hop are dropped, except those an upgrade needs.
    pub fn relay(request: &Request, target: Target, path: &str, head_timeout: Duration) -> Self {
        let upgrading = request.headers.get("upgrade").is_some();
        let mut headers = Headers::new();
        for (name, value) in request.headers.iter() {
            let hop = crate::dial::is_hop_header(name);
            let keep_for_upgrade = upgrading
                && (name.eq_ignore_ascii_case("upgrade")
                    || name.eq_ignore_ascii_case("connection"));
            if (!hop || keep_for_upgrade) && !name.eq_ignore_ascii_case("host") {
                headers.add(name, value);
            }
        }
        let full = if request.query.is_empty() {
            path.to_string()
        } else {
            format!("{path}?{}", request.query)
        };
        Self {
            target,
            method: request.method.clone(),
            path: full,
            headers,
            body: request.body.clone(),
            head_timeout,
        }
    }
}

/// What is done with a request whose head has arrived and whose body has not been read.
pub enum Admission {
    /// Read the body, within the server's limit, and give the request to [`Handler::handle`].
    Handle,
    /// Read a body of at most `body_limit` bytes (never more than the server's limit) and give
    /// the whole request to `then`, which holds whatever was decided from the head.
    Read { body_limit: usize, then: Answering },
    /// Answer now. The body is not read, and a request that has one ends the connection.
    Refuse(Response),
}

/// The rest of the answer to an admitted request.
pub type Answering = Box<dyn FnOnce(Request) -> Response + Send>;

/// Where a handler is called from.
pub trait Handler: Send + Sync + 'static {
    /// Looks at the head of a request (method, path, query, headers and peer; the body is empty)
    /// before anything of its body is read. Runs on a worker thread and may block.
    fn admit(&self, _head: &Request) -> Admission {
        Admission::Handle
    }

    /// Answers one request. Runs on a worker thread and may block.
    fn handle(&self, request: Request) -> Response;
}

impl<F> Handler for F
where
    F: Fn(Request) -> Response + Send + Sync + 'static,
{
    fn handle(&self, request: Request) -> Response {
        self(request)
    }
}

/// Where a server listens.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Listen {
    Tcp(SocketAddr),
    #[cfg(unix)]
    Unix(PathBuf),
    /// A Windows named pipe, written `\\.\pipe\name`.
    #[cfg(windows)]
    Pipe(String),
}

/// Where a server actually listens (the port is known once it is bound).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Bound {
    Tcp(SocketAddr),
    #[cfg(unix)]
    Unix(PathBuf),
    #[cfg(windows)]
    Pipe(String),
}

/// Every limit of a server. Nothing else in the crate sets a size or a time.
#[derive(Clone, Debug)]
pub struct Limits {
    /// Largest request head (request line and headers), in bytes. At least 8192 is used.
    /// Measured exact at 8192 and at 20000; at 100000 a head of 114688 bytes got through, so for
    /// very large limits treat it as approximate.
    pub header_bytes: usize,
    /// Largest request body, in bytes.
    pub body_bytes: usize,
    /// Most open connections; one more gets a 503 and is closed.
    pub connections: usize,
    /// Most requests handled at once; one more gets a 503.
    pub workers: usize,
    /// A peer must get its request head, and then its request body, to the server within this
    /// long (the head from its first byte, the body from the end of the head); a slower or silent peer is closed.
    pub read: Duration,
    /// A peer that takes nothing for this long while we write is closed.
    pub write: Duration,
    /// A connection with no request in progress is closed after this long.
    pub idle: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            header_bytes: 16 * 1024,
            body_bytes: 8 * 1024 * 1024,
            connections: 256,
            workers: 32,
            read: Duration::from_secs(10),
            write: Duration::from_secs(30),
            idle: Duration::from_secs(60),
        }
    }
}

/// Where a client connects.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    Http {
        host: String,
        port: u16,
    },
    Https {
        host: String,
        port: u16,
    },
    #[cfg(unix)]
    Unix(PathBuf),
    /// A Windows named pipe, written `\\.\pipe\name`.
    #[cfg(windows)]
    Pipe(String),
}

impl Target {
    /// Plain HTTP to a host and port.
    pub fn http(host: &str, port: u16) -> Self {
        Self::Http {
            host: host.to_string(),
            port,
        }
    }

    /// HTTP over TLS to a host and port.
    pub fn https(host: &str, port: u16) -> Self {
        Self::Https {
            host: host.to_string(),
            port,
        }
    }
}

/// The limits of a client.
#[derive(Clone, Debug)]
pub struct ClientLimits {
    /// Longest wait for a connection to open.
    pub connect: Duration,
    /// Longest wait for a whole call (connect, send, and the whole answer for `send`; the start of
    /// the answer for `open`).
    pub total: Duration,
    /// Largest answer `send` will keep, in bytes.
    pub response_bytes: usize,
    /// For `open`: longest silence between two chunks.
    pub stream_idle: Duration,
}

impl Default for ClientLimits {
    fn default() -> Self {
        Self {
            connect: Duration::from_secs(5),
            total: Duration::from_secs(30),
            response_bytes: 16 * 1024 * 1024,
            stream_idle: Duration::from_secs(120),
        }
    }
}

/// One request to send.
#[derive(Clone, Debug)]
pub struct Outgoing {
    pub method: Method,
    /// Path and query, as `/a/b?c=d`.
    pub path: String,
    pub headers: Headers,
    pub body: Vec<u8>,
}

impl Outgoing {
    /// A request without a body.
    pub fn get(path: &str) -> Self {
        Self {
            method: Method::Get,
            path: path.to_string(),
            headers: Headers::new(),
            body: Vec::new(),
        }
    }

    /// A request with a JSON body.
    pub fn post_json(path: &str, json: impl Into<Vec<u8>>) -> Self {
        Self {
            method: Method::Post,
            path: path.to_string(),
            headers: Headers::new().with("content-type", "application/json"),
            body: json.into(),
        }
    }
}

/// A whole answer.
#[derive(Clone, Debug)]
pub struct Reply {
    pub status: u16,
    pub headers: Headers,
    pub body: Vec<u8>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headers_compare_names_without_case_and_keep_repeats() {
        let mut h = Headers::new()
            .with("Set-Cookie", "a=1")
            .with("set-cookie", "b=2")
            .with("X-A", "1");
        assert_eq!(h.get("SET-COOKIE"), Some("a=1"));
        assert_eq!(h.get_all("set-cookie").collect::<Vec<_>>(), ["a=1", "b=2"]);
        h.set("x-a", "2");
        assert_eq!(h.get("X-A"), Some("2"));
        assert_eq!(h.len(), 3);
        h.remove("set-cookie");
        assert_eq!(h.len(), 1);
    }

    #[test]
    fn methods_round_trip_through_their_text() {
        for m in [
            "GET", "HEAD", "POST", "PUT", "PATCH", "DELETE", "OPTIONS", "PROPFIND",
        ] {
            assert_eq!(Method::parse(m).as_str(), m);
        }
        assert_eq!(Method::parse("get"), Method::Other("get".into()));
    }

    #[test]
    fn a_local_peer_is_local_and_a_remote_one_is_not() {
        assert!(Peer::Local.is_local());
        assert!(Peer::Tcp("127.0.0.1:5".parse().unwrap()).is_local());
        assert!(!Peer::Tcp("10.1.2.3:5".parse().unwrap()).is_local());
        // A loopback peer that arrives on a dual-stack socket is still this computer.
        assert!(Peer::Tcp("[::ffff:127.0.0.1]:5".parse().unwrap()).is_local());
        assert!(!Peer::Tcp("[::ffff:10.1.2.3]:5".parse().unwrap()).is_local());
    }

    #[test]
    fn relay_drops_first_hop_headers_but_keeps_what_an_upgrade_needs() {
        let req = Request {
            method: Method::Get,
            path: "/apps/x/ws".into(),
            query: "a=1".into(),
            headers: Headers::new()
                .with("host", "kernel")
                .with("connection", "Upgrade")
                .with("upgrade", "websocket")
                .with("keep-alive", "5")
                .with("cookie", "session=zzz")
                .with("x-keep", "yes"),
            body: vec![],
            peer: Peer::Local,
        };
        let up = Upstream::relay(
            &req,
            Target::http("localhost", 1),
            "/ws",
            Duration::from_secs(1),
        );
        assert_eq!(up.path, "/ws?a=1");
        assert_eq!(up.headers.get("upgrade"), Some("websocket"));
        assert_eq!(up.headers.get("connection"), Some("Upgrade"));
        assert!(up.headers.get("keep-alive").is_none() && up.headers.get("host").is_none());
        assert_eq!(up.headers.get("x-keep"), Some("yes"));
    }
}
