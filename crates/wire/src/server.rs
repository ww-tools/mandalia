//! The blocking server: `serve` starts it, handlers run on a bounded pool of threads.

use crate::dial::{BodyBox, BoxErr, Dialer, full_body, headers_from, is_hop_header, tls_config};
use crate::error::WireError;
use crate::io::{BoxIo, ConnState, Counter, Either, Guarded, Slot, race};
use crate::types::{
    Admission, Body, Bound, Handler, Headers, Limits, Listen, Method, Peer, Request, Response,
    Upstream,
};
use http_body_util::BodyExt;
use hyper::body::{Body as HttpBody, Bytes, Frame, Incoming, SizeHint};
use hyper::header::{
    CONNECTION, CONTENT_LENGTH, CONTENT_TYPE, EXPECT, HeaderName, HeaderValue, RETRY_AFTER,
    TRANSFER_ENCODING, UPGRADE,
};
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::upgrade::OnUpgrade;
use hyper_util::rt::TokioIo;
use std::convert::Infallible;
use std::future::{Future, poll_fn};
use std::pin::{Pin, pin};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::task::{Context, Poll};
use std::time::{Duration, Instant};
use tokio::runtime::{Builder, Runtime};
use tokio::sync::{mpsc, watch};
use tokio::time::{sleep, timeout};

/// How often a stream's bridge thread looks at whether the peer is still there.
const BRIDGE_POLL: Duration = Duration::from_millis(40);
/// The smallest header buffer hyper allows.
const MIN_HEADER_BUFFER: usize = 8192;

/// A running server. Dropping it stops it too.
pub struct Server {
    runtime: Option<Runtime>,
    shared: Arc<Shared>,
    stop_tx: watch::Sender<bool>,
    bound: Bound,
    /// Which file the socket is (device, inode), so that stopping removes only our own file.
    #[cfg(unix)]
    socket_id: Option<(u64, u64)>,
}

impl std::fmt::Debug for Server {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Server")
            .field("bound", &self.bound)
            .finish()
    }
}

struct Shared {
    handler: Arc<dyn Handler>,
    limits: Limits,
    conns: Arc<Counter>,
    workers: Arc<Counter>,
    received: Arc<AtomicU64>,
    stopping: AtomicBool,
    dialer: Dialer,
}

/// Starts a server and returns at once; it runs on its own threads until `stop` or drop.
pub fn serve(
    listen: Listen,
    limits: Limits,
    handler: Arc<dyn Handler>,
) -> Result<Server, WireError> {
    let runtime = Builder::new_multi_thread()
        .worker_threads(2)
        .max_blocking_threads(
            limits
                .workers
                .saturating_add(limits.connections)
                .saturating_add(4),
        )
        .thread_name("wire-server")
        .enable_all()
        .build()
        .map_err(|e| WireError::Internal(format!("server runtime: {e}")))?;
    let (acceptor, bound) = {
        let _in = runtime.enter();
        Acceptor::bind(listen)?
    };
    let dialer = {
        let _in = runtime.enter();
        Dialer::new(limits.read, tls_config(None)?)
    };
    let (stop_tx, stop_rx) = watch::channel(false);
    let shared = Arc::new(Shared {
        handler,
        limits,
        conns: Arc::new(Counter::default()),
        workers: Arc::new(Counter::default()),
        received: Arc::default(),
        stopping: AtomicBool::new(false),
        dialer,
    });
    runtime.spawn(accept_loop(acceptor, Arc::clone(&shared), stop_rx));
    #[cfg(unix)]
    let socket_id = match &bound {
        Bound::Unix(path) => file_id(path),
        Bound::Tcp(_) => None,
    };
    Ok(Server {
        runtime: Some(runtime),
        shared,
        stop_tx,
        bound,
        #[cfg(unix)]
        socket_id,
    })
}

impl Server {
    /// Where the server listens (the real port when port 0 was asked for).
    pub fn address(&self) -> Bound {
        self.bound.clone()
    }

    #[cfg(test)]
    /// Connections open right now.
    pub(crate) fn open_connections(&self) -> usize {
        self.shared.conns.used()
    }

    #[cfg(test)]
    /// Handlers running right now.
    pub(crate) fn busy_workers(&self) -> usize {
        self.shared.workers.used()
    }

    #[cfg(test)]
    /// How many times the server's own connection code panicked. Always zero when it works.
    pub(crate) fn internal_panics(&self) -> usize {
        self.shared.conns.panics()
    }

    /// Bytes read from all peers since the server started.
    pub fn bytes_received(&self) -> u64 {
        self.shared.received.load(Ordering::Acquire)
    }

    /// Stops gracefully: no new connections, open streams end, running requests finish (up to the
    /// larger of the read and write limits), then every thread is joined.
    pub fn stop(mut self) -> Result<(), WireError> {
        self.shutdown(self.shared.limits.read.max(self.shared.limits.write));
        Ok(())
    }

    /// Like [`Server::stop`], but whatever is still running after about `grace` is left behind
    /// (for a program that is about to end).
    pub fn stop_within(mut self, grace: Duration) {
        self.shutdown(grace);
    }

    fn shutdown(&mut self, grace: Duration) {
        let Some(runtime) = self.runtime.take() else {
            return;
        };
        self.shared.stopping.store(true, Ordering::Release);
        let _ = self.stop_tx.send(true);
        let deadline = Instant::now() + grace;
        while self.shared.conns.used() > 0 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        runtime.shutdown_timeout(grace);
        #[cfg(unix)]
        if let Bound::Unix(path) = &self.bound
            && file_id(path) == self.socket_id
        {
            let _ = std::fs::remove_file(path);
        }
    }
}

#[cfg(unix)]
fn file_id(path: &std::path::Path) -> Option<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    let meta = std::fs::symlink_metadata(path).ok()?;
    Some((meta.dev(), meta.ino()))
}

impl Drop for Server {
    fn drop(&mut self) {
        self.shutdown(self.shared.limits.read.max(self.shared.limits.write));
    }
}

enum Acceptor {
    Tcp(tokio::net::TcpListener),
    #[cfg(unix)]
    Unix(tokio::net::UnixListener),
    #[cfg(windows)]
    Pipe {
        name: String,
        /// The instance clients connect to next; `None` when making it failed and must be retried.
        next: Option<tokio::net::windows::named_pipe::NamedPipeServer>,
    },
}

impl Acceptor {
    fn bind(listen: Listen) -> Result<(Self, Bound), WireError> {
        match listen {
            Listen::Tcp(addr) => {
                let std_listener = std::net::TcpListener::bind(addr)
                    .map_err(|e| WireError::Listen(format!("{addr}: {e}")))?;
                std_listener
                    .set_nonblocking(true)
                    .map_err(|e| WireError::Listen(e.to_string()))?;
                let local = std_listener
                    .local_addr()
                    .map_err(|e| WireError::Listen(e.to_string()))?;
                let l = tokio::net::TcpListener::from_std(std_listener)
                    .map_err(|e| WireError::Listen(e.to_string()))?;
                Ok((Self::Tcp(l), Bound::Tcp(local)))
            }
            #[cfg(unix)]
            Listen::Unix(path) => {
                use std::os::unix::fs::{FileTypeExt, PermissionsExt};
                if let Ok(meta) = std::fs::symlink_metadata(&path) {
                    if !meta.file_type().is_socket() {
                        return Err(WireError::Listen(format!(
                            "{} exists and is not a socket",
                            path.display()
                        )));
                    }
                    // A socket nobody answers on is left over from a crash; one somebody answers on
                    // belongs to a running program and is never taken over.
                    if std::os::unix::net::UnixStream::connect(&path).is_ok() {
                        return Err(WireError::Listen(format!(
                            "{}: another program is already listening there",
                            path.display()
                        )));
                    }
                    std::fs::remove_file(&path)
                        .map_err(|e| WireError::Listen(format!("{}: {e}", path.display())))?;
                }
                let l = std::os::unix::net::UnixListener::bind(&path)
                    .map_err(|e| WireError::Listen(format!("{}: {e}", path.display())))?;
                let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
                l.set_nonblocking(true)
                    .map_err(|e| WireError::Listen(e.to_string()))?;
                let l = tokio::net::UnixListener::from_std(l)
                    .map_err(|e| WireError::Listen(e.to_string()))?;
                Ok((Self::Unix(l), Bound::Unix(path)))
            }
            #[cfg(windows)]
            Listen::Pipe(name) => {
                use tokio::net::windows::named_pipe::ServerOptions;
                let first = ServerOptions::new()
                    .first_pipe_instance(true)
                    .reject_remote_clients(true)
                    .create(&name)
                    .map_err(|e| WireError::Listen(format!("{name}: {e}")))?;
                Ok((
                    Self::Pipe {
                        name: name.clone(),
                        next: Some(first),
                    },
                    Bound::Pipe(name),
                ))
            }
        }
    }

    async fn accept(&mut self) -> std::io::Result<(BoxIo, Peer)> {
        match self {
            Self::Tcp(l) => {
                let (s, addr) = l.accept().await?;
                let _ = s.set_nodelay(true);
                Ok((Box::new(s), Peer::Tcp(addr)))
            }
            #[cfg(unix)]
            Self::Unix(l) => {
                let (s, _) = l.accept().await?;
                Ok((Box::new(s), Peer::Local))
            }
            #[cfg(windows)]
            Self::Pipe { name, next } => {
                use tokio::net::windows::named_pipe::ServerOptions;
                let instance = match next.take() {
                    Some(i) => i,
                    None => ServerOptions::new()
                        .reject_remote_clients(true)
                        .create(&*name)?,
                };
                // If waiting fails the instance is dropped, and a fresh one is made on the next call;
                // a connected instance is never handed out twice.
                instance.connect().await?;
                *next = ServerOptions::new()
                    .reject_remote_clients(true)
                    .create(&*name)
                    .ok();
                Ok((Box::new(instance), Peer::Local))
            }
        }
    }
}

async fn wait_stop(rx: &mut watch::Receiver<bool>) {
    while !*rx.borrow() {
        if rx.changed().await.is_err() {
            return;
        }
    }
}

async fn accept_loop(mut acceptor: Acceptor, shared: Arc<Shared>, stop: watch::Receiver<bool>) {
    let mut watcher = stop.clone();
    loop {
        match race(wait_stop(&mut watcher), acceptor.accept()).await {
            Either::First(()) => break,
            Either::Second(Ok((io, peer))) => {
                tokio::spawn(connection(Arc::clone(&shared), io, peer, stop.clone()));
            }
            Either::Second(Err(_)) => sleep(Duration::from_millis(50)).await,
        }
    }
}

/// Keeps one connection's slot and clock state alive for as long as anything uses the connection,
/// including a tunnel that outlives the request that made it.
struct ConnGuard {
    state: Arc<ConnState>,
    _slot: Slot,
}

/// Marks a request as being answered, so the connection's silence clock stays off.
struct InFlight(Arc<ConnState>);

impl InFlight {
    fn new(state: &Arc<ConnState>) -> Self {
        state.inflight.fetch_add(1, Ordering::AcqRel);
        state.mid_request.store(false, Ordering::Release);
        Self(Arc::clone(state))
    }
}

impl Drop for InFlight {
    fn drop(&mut self) {
        self.0.inflight.fetch_sub(1, Ordering::AcqRel);
    }
}

/// The whole answer sent to a connection that arrives when every slot is taken.
fn raw_busy() -> Vec<u8> {
    let body = "{\"code\":\"busy\",\"message\":\"The server is busy. Try again in a moment.\"}\n";
    format!(
        "HTTP/1.1 503 Service Unavailable\r\ncontent-type: application/json\r\ncontent-length: {}\r\nretry-after: 1\r\nconnection: close\r\n\r\n{body}",
        body.len()
    )
    .into_bytes()
}

async fn connection(shared: Arc<Shared>, mut io: BoxIo, peer: Peer, stop: watch::Receiver<bool>) {
    use tokio::io::AsyncWriteExt;
    let limits = shared.limits.clone();
    let Some(slot) = shared.conns.take(limits.connections) else {
        let _ = timeout(limits.write, async {
            let _ = io.write_all(&raw_busy()).await;
            let _ = io.shutdown().await;
        })
        .await;
        return;
    };
    let state = Arc::new(ConnState {
        received: Arc::clone(&shared.received),
        ..ConnState::default()
    });
    let seen = Arc::clone(&state);
    let guard = Arc::new(ConnGuard {
        state: Arc::clone(&state),
        _slot: slot,
    });
    let guarded = Guarded::new(io, state, limits.read, limits.idle, limits.write);
    let svc_shared = Arc::clone(&shared);
    let svc_stop = stop.clone();
    let svc = service_fn(move |req: hyper::Request<Incoming>| {
        let (s, p, g, st) = (
            Arc::clone(&svc_shared),
            peer.clone(),
            Arc::clone(&guard),
            svc_stop.clone(),
        );
        async move { Ok::<_, Infallible>(answer(s, p, g, st, req).await) }
    });
    let conn = http1::Builder::new()
        // The head deadline and the idle clock live in `Guarded`, which sees every byte.
        .max_buf_size(limits.header_bytes.max(MIN_HEADER_BUFFER))
        .serve_connection(TokioIo::new(guarded), svc)
        .with_upgrades();
    let mut conn = pin!(conn);
    let mut watcher = stop;
    let mut stopper = pin!(wait_stop(&mut watcher));
    let mut graceful = false;
    let _ = poll_fn(|cx| {
        if !graceful && stopper.as_mut().poll(cx).is_ready() {
            graceful = true;
            conn.as_mut().graceful_shutdown();
            // A request whose head is still arriving has not started: nothing waits for it.
            if seen.mid_request.load(Ordering::Acquire)
                && seen.inflight.load(Ordering::Acquire) == 0
            {
                return Poll::Ready(Ok(()));
            }
        }
        conn.as_mut().poll(cx)
    })
    .await;
}

fn reply(status: u16, code: &str, message: &str, close: bool) -> hyper::Response<BodyBox> {
    let body = format!("{{\"code\":\"{code}\",\"message\":\"{message}\"}}\n");
    let mut r = hyper::Response::new(full_body(body.into_bytes()));
    *r.status_mut() =
        hyper::StatusCode::from_u16(status).unwrap_or(hyper::StatusCode::INTERNAL_SERVER_ERROR);
    r.headers_mut()
        .insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    if close {
        r.headers_mut()
            .insert(CONNECTION, HeaderValue::from_static("close"));
    }
    if status == 503 {
        r.headers_mut()
            .insert(RETRY_AFTER, HeaderValue::from_static("1"));
    }
    r
}

enum BodyFail {
    TooLarge,
    Slow,
    Broken,
}

async fn read_body(body: &mut Incoming, limit: usize, read: Duration) -> Result<Vec<u8>, BodyFail> {
    let mut out = Vec::new();
    // The whole body must arrive within `read`: a peer that sends one byte at a time, each just
    // before the silence clock runs out, would otherwise hold its connection for as long as it likes.
    let deadline = Instant::now() + read;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match timeout(left, body.frame()).await {
            Err(_) => return Err(BodyFail::Slow),
            Ok(None) => return Ok(out),
            Ok(Some(Err(_))) => return Err(BodyFail::Broken),
            Ok(Some(Ok(frame))) => {
                if let Ok(data) = frame.into_data() {
                    if out.len() + data.len() > limit {
                        return Err(BodyFail::TooLarge);
                    }
                    out.extend_from_slice(&data);
                }
            }
        }
    }
}

/// Takes in and throws away the rest of a body that was refused for its size. A connection
/// closed with bytes still arriving is reset, and the sender may then see a broken
/// connection instead of the answer that says why. Bounded in size and in time.
fn discard(mut body: Incoming, limit: usize, read: Duration) {
    let most = limit.saturating_mul(4).saturating_add(8 << 20);
    tokio::spawn(async move {
        let _ = timeout(read, async {
            let mut seen = 0_usize;
            while let Some(Ok(frame)) = body.frame().await {
                seen = seen.saturating_add(frame.data_ref().map_or(0, Bytes::len));
                if seen > most {
                    break;
                }
            }
        })
        .await;
    });
}

const TOO_LARGE: &str = "That request is bigger than this server accepts.";

fn internal() -> hyper::Response<BodyBox> {
    reply(500, "internal", "Something went wrong on our side.", true)
}

fn busy_reply() -> hyper::Response<BodyBox> {
    reply(
        503,
        "busy",
        "The server is busy. Try again in a moment.",
        false,
    )
}

fn body_failed(why: &BodyFail) -> hyper::Response<BodyBox> {
    match why {
        BodyFail::TooLarge => reply(413, "too_large", TOO_LARGE, true),
        BodyFail::Slow => reply(
            408,
            "too_slow",
            "The request took too long to arrive.",
            true,
        ),
        BodyFail::Broken => reply(400, "bad_request", "The request could not be read.", true),
    }
}

/// The handler's word on a request whose body is still unread.
async fn admitted(shared: &Arc<Shared>, head: Request) -> Option<(Request, Admission)> {
    let handler = Arc::clone(&shared.handler);
    tokio::task::spawn_blocking(move || {
        let admission = handler.admit(&head);
        (head, admission)
    })
    .await
    .ok()
}

async fn answer(
    shared: Arc<Shared>,
    peer: Peer,
    guard: Arc<ConnGuard>,
    stop: watch::Receiver<bool>,
    mut req: hyper::Request<Incoming>,
) -> hyper::Response<BodyBox> {
    let busy = InFlight::new(&guard.state);
    let limits = &shared.limits;
    let declared = req
        .headers()
        .get(CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.trim().parse::<u64>().ok());
    let on_upgrade = req
        .headers()
        .contains_key(UPGRADE)
        .then(|| hyper::upgrade::on(&mut req));
    let waits = req.headers().contains_key(EXPECT);
    let (parts, mut body) = req.into_parts();
    let head = Request {
        method: Method::parse(parts.method.as_str()),
        path: parts.uri.path().to_string(),
        query: parts.uri.query().unwrap_or("").to_string(),
        headers: headers_from(&parts.headers),
        body: Vec::new(),
        peer,
    };
    let Some((mut request, admission)) = admitted(&shared, head).await else {
        return internal();
    };
    let (limit, then) = match admission {
        Admission::Handle => (limits.body_bytes, None),
        Admission::Read { body_limit, then } => (body_limit.min(limits.body_bytes), Some(then)),
        Admission::Refuse(response) => {
            let unread = !body.is_end_stream();
            let mut out = render(&shared, response, on_upgrade, &guard, stop).await;
            // What is left of the body would be read as the next request.
            if unread {
                out.headers_mut()
                    .insert(CONNECTION, HeaderValue::from_static("close"));
            }
            let (head, body) = out.into_parts();
            return hyper::Response::from_parts(head, hold(body, busy));
        }
    };
    if declared.is_some_and(|n| n > limit as u64) {
        // One who waits to be told to send has sent nothing yet.
        if !waits {
            discard(body, limit, limits.read);
        }
        return body_failed(&BodyFail::TooLarge);
    }
    request.body = match read_body(&mut body, limit, limits.read).await {
        Ok(b) => b,
        Err(why) => {
            if matches!(why, BodyFail::TooLarge) {
                discard(body, limit, limits.read);
            }
            return body_failed(&why);
        }
    };
    let Some(slot) = shared.workers.take(limits.workers) else {
        return busy_reply();
    };
    let handler = Arc::clone(&shared.handler);
    let response = match tokio::task::spawn_blocking(move || {
        let _slot = slot;
        match then {
            Some(then) => then(request),
            None => handler.handle(request),
        }
    })
    .await
    {
        Ok(r) => r,
        Err(_) => return reply(500, "internal", "Something went wrong on our side.", false),
    };
    let out = render(&shared, response, on_upgrade, &guard, stop).await;
    let (head, body) = out.into_parts();
    hyper::Response::from_parts(head, hold(body, busy))
}

/// A body that keeps its request marked as in progress until it is done or dropped.
struct HeldBody {
    inner: BodyBox,
    _busy: InFlight,
}

impl HttpBody for HeldBody {
    type Data = Bytes;
    type Error = BoxErr;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, BoxErr>>> {
        Pin::new(&mut self.inner).poll_frame(cx)
    }

    fn is_end_stream(&self) -> bool {
        self.inner.is_end_stream()
    }

    fn size_hint(&self) -> SizeHint {
        self.inner.size_hint()
    }
}

fn hold(inner: BodyBox, busy: InFlight) -> BodyBox {
    HeldBody { inner, _busy: busy }.boxed_unsync()
}

fn apply_headers(out: &mut hyper::HeaderMap, headers: &Headers) -> Result<(), ()> {
    for (name, value) in headers.iter() {
        if name.eq_ignore_ascii_case("content-length")
            || name.eq_ignore_ascii_case("transfer-encoding")
        {
            continue;
        }
        let n = HeaderName::from_bytes(name.as_bytes()).map_err(|_| ())?;
        let v = HeaderValue::from_str(value).map_err(|_| ())?;
        out.append(n, v);
    }
    Ok(())
}

async fn render(
    shared: &Arc<Shared>,
    response: Response,
    on_upgrade: Option<OnUpgrade>,
    guard: &Arc<ConnGuard>,
    stop: watch::Receiver<bool>,
) -> hyper::Response<BodyBox> {
    let Response {
        status,
        headers,
        body,
    } = response;
    let bad = || reply(500, "internal", "Something went wrong on our side.", false);
    if let Body::Forward(up) = body {
        return forward(shared, up, on_upgrade, guard, stop).await;
    }
    let Ok(code) = hyper::StatusCode::from_u16(status) else {
        return bad();
    };
    let mut out = match body {
        Body::Bytes(bytes) => hyper::Response::new(full_body(bytes)),
        Body::Stream(chunks) => hyper::Response::new(stream_body(shared, chunks)),
        Body::Forward(_) => return bad(),
    };
    *out.status_mut() = code;
    if apply_headers(out.headers_mut(), &headers).is_err() {
        return bad();
    }
    out
}

/// Turns a blocking channel into a body. A thread reads the channel; when the peer goes away the
/// body is dropped, the thread sees it and drops the channel, and the handler's sender fails.
fn stream_body(shared: &Arc<Shared>, chunks: std::sync::mpsc::Receiver<Vec<u8>>) -> BodyBox {
    let (tx, rx) = mpsc::channel::<Result<Frame<Bytes>, BoxErr>>(8);
    let shared = Arc::clone(shared);
    tokio::task::spawn_blocking(move || {
        loop {
            if shared.stopping.load(Ordering::Acquire) || tx.is_closed() {
                break;
            }
            match chunks.recv_timeout(BRIDGE_POLL) {
                Ok(bytes) => {
                    if tx
                        .blocking_send(Ok(Frame::data(Bytes::from(bytes))))
                        .is_err()
                    {
                        break;
                    }
                }
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
    });
    ChannelBody { rx }.boxed_unsync()
}

struct ChannelBody {
    rx: mpsc::Receiver<Result<Frame<Bytes>, BoxErr>>,
}

impl HttpBody for ChannelBody {
    type Data = Bytes;
    type Error = BoxErr;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, BoxErr>>> {
        self.rx.poll_recv(cx)
    }
}

async fn forward(
    shared: &Arc<Shared>,
    up: Upstream,
    on_upgrade: Option<OnUpgrade>,
    guard: &Arc<ConnGuard>,
    stop: watch::Receiver<bool>,
) -> hyper::Response<BodyBox> {
    let call = shared
        .dialer
        .dispatch(&up.target, &up.method, &up.path, &up.headers, up.body);
    let mut resp = match timeout(up.head_timeout, call).await {
        Err(_) => {
            return reply(
                504,
                "upstream_slow",
                "The other program took too long to answer.",
                false,
            );
        }
        Ok(Err(_)) => {
            return reply(
                502,
                "upstream_failed",
                "The other program could not be reached.",
                false,
            );
        }
        Ok(Ok(r)) => r,
    };
    let status = resp.status();
    let upgrading = status == hyper::StatusCode::SWITCHING_PROTOCOLS && on_upgrade.is_some();
    let theirs = upgrading.then(|| hyper::upgrade::on(&mut resp));
    let (parts, body) = resp.into_parts();
    let mut out = if upgrading {
        hyper::Response::new(full_body(Vec::new()))
    } else {
        hyper::Response::new(body.map_err(|e| -> BoxErr { Box::new(e) }).boxed_unsync())
    };
    *out.status_mut() = status;
    for (name, value) in &parts.headers {
        let keep = upgrading || !is_hop_header(name.as_str());
        if keep && name != TRANSFER_ENCODING {
            out.headers_mut().append(name.clone(), value.clone());
        }
    }
    if let (Some(ours), Some(theirs)) = (on_upgrade, theirs) {
        let held = InFlight::new(&guard.state);
        tokio::spawn(tunnel(ours, theirs, Arc::clone(guard), held, stop));
    }
    out
}

/// Copies both ways between two upgraded connections and closes both when either side ends.
async fn tunnel(
    ours: OnUpgrade,
    theirs: OnUpgrade,
    _guard: Arc<ConnGuard>,
    _held: InFlight,
    stop: watch::Receiver<bool>,
) {
    use tokio::io::{AsyncWriteExt, copy, split};
    let (Ok(down), Ok(up)) = (ours.await, theirs.await) else {
        return;
    };
    let (mut down_r, mut down_w) = split(TokioIo::new(down));
    let (mut up_r, mut up_w) = split(TokioIo::new(up));
    let mut watcher = stop;
    let both = race(copy(&mut down_r, &mut up_w), copy(&mut up_r, &mut down_w));
    let _ = race(both, wait_stop(&mut watcher)).await;
    let _ = timeout(Duration::from_millis(200), async {
        let _ = up_w.shutdown().await;
        let _ = down_w.shutdown().await;
    })
    .await;
}
