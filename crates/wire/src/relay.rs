//! The model relay (ADR 0012): a `CONNECT` proxy that passes bytes to an exact list of names and
//! ports and refuses everything else. It never reads what passes, and its log lines hold names
//! and counts only.

use crate::error::WireError;
use crate::io::{Counter, Either, Slot, race};
use crate::relay_rules::{Refusal, Subnet, is_name, is_numeric, is_public, parse_head};
use std::fmt;
use std::io;
use std::net::{SocketAddr, ToSocketAddrs};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::runtime::{Builder, Runtime};
use tokio::sync::watch;
use tokio::time::{sleep, timeout};

/// How long stopping waits for the tunnels to be gone.
const STOP_GRACE: Duration = Duration::from_secs(2);
/// What is still read from a refused peer, so that closing does not throw its answer away.
const DRAIN_BYTES: usize = 64 * 1024;
const DRAIN_TIME: Duration = Duration::from_secs(1);
const PIECE: usize = 16 * 1024;

/// What the relay may reach and how much it takes on.
#[derive(Clone, Debug)]
pub struct RelayConfig {
    /// Where to listen.
    pub listen: SocketAddr,
    /// The only network whose callers are served; anyone else is hung up on.
    pub from: Subnet,
    /// The only names and ports that are passed on.
    pub allow: Vec<(String, u16)>,
    /// Lets a name point at a loopback or private address. For tests only.
    pub allow_private: bool,
    pub limits: RelayLimits,
}

/// Sizes and clocks of the relay.
#[derive(Clone, Copy, Debug)]
pub struct RelayLimits {
    /// Connections open at once; more are refused.
    pub tunnels: usize,
    /// The longest request head.
    pub head_bytes: usize,
    /// The whole request head must be in by then.
    pub head_time: Duration,
    /// For looking the name up, and again for connecting.
    pub connect: Duration,
    /// A tunnel with no byte in either direction, or one side taking none, ends after this.
    pub idle: Duration,
}

impl Default for RelayLimits {
    fn default() -> Self {
        Self {
            tunnels: 64,
            head_bytes: 8192,
            head_time: Duration::from_secs(10),
            connect: Duration::from_secs(10),
            idle: Duration::from_secs(600),
        }
    }
}

/// What the relay has done since it started.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RelayCounts {
    /// Tunnels that were opened, and those open now.
    pub opened: u64,
    pub open: u64,
    /// Refusals, by reason.
    pub bad_request: u64,
    pub method: u64,
    pub address: u64,
    pub host: u64,
    pub port: u64,
    pub private: u64,
    pub busy: u64,
    pub unreachable: u64,
    /// Callers from another network.
    pub strangers: u64,
    /// Bytes of ended tunnels: towards the named host, and back.
    pub sent: u64,
    pub received: u64,
}

impl fmt::Display for RelayCounts {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let refused = self.bad_request
            + self.method
            + self.address
            + self.host
            + self.port
            + self.private
            + self.busy
            + self.strangers;
        write!(
            f,
            "{} opened, {refused} refused, {} not reached, {} bytes out, {} bytes back",
            self.opened, self.unreachable, self.sent, self.received
        )
    }
}

type Log = Arc<dyn Fn(&str) + Send + Sync>;
pub(crate) type Resolve = Arc<dyn Fn(&str, u16) -> io::Result<Vec<SocketAddr>> + Send + Sync>;

struct Shared {
    config: RelayConfig,
    resolve: Resolve,
    log: Log,
    open: Arc<Counter>,
    /// Refusals of a full relay that are being answered.
    turned_away: Arc<Counter>,
    counts: Mutex<RelayCounts>,
}

impl Shared {
    fn count(&self, change: impl FnOnce(&mut RelayCounts)) {
        change(&mut self.counts.lock().unwrap_or_else(PoisonError::into_inner));
    }

    fn refused(&self, why: Refusal, to: Option<(&str, u16)>) {
        self.count(|c| {
            let slot = match why {
                Refusal::BadRequest | Refusal::TooLarge | Refusal::Slow => &mut c.bad_request,
                Refusal::Method => &mut c.method,
                Refusal::Address => &mut c.address,
                Refusal::Host => &mut c.host,
                Refusal::Port => &mut c.port,
                Refusal::Private => &mut c.private,
                Refusal::Busy => &mut c.busy,
                Refusal::Stranger => &mut c.strangers,
                Refusal::Unreachable | Refusal::ConnectTimeout => &mut c.unreachable,
            };
            *slot += 1;
        });
        let to = to.map_or_else(String::new, |(host, port)| format!(" {host}:{port}"));
        (self.log)(&format!("relay: refused{to}: {}", why.words()));
    }
}

/// A running relay. Dropping it stops it too.
pub struct Relay {
    runtime: Option<Runtime>,
    shared: Arc<Shared>,
    stop_tx: watch::Sender<bool>,
    address: SocketAddr,
}

impl fmt::Debug for Relay {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Relay")
            .field("address", &self.address)
            .finish()
    }
}

/// Starts a relay and returns at once; it runs on its own threads until `stop` or drop. `log`
/// takes one line at a time.
pub fn relay(
    config: RelayConfig,
    log: impl Fn(&str) + Send + Sync + 'static,
) -> Result<Relay, WireError> {
    let system: Resolve = Arc::new(|host, port| Ok((host, port).to_socket_addrs()?.collect()));
    start(config, system, Arc::new(log))
}

pub(crate) fn start(
    mut config: RelayConfig,
    resolve: Resolve,
    log: Log,
) -> Result<Relay, WireError> {
    for (host, port) in &mut config.allow {
        if !is_name(host) || is_numeric(host) || *port == 0 {
            return Err(WireError::Input(
                "the list takes host names with a port, not addresses".into(),
            ));
        }
        host.make_ascii_lowercase();
    }
    let runtime = Builder::new_multi_thread()
        .worker_threads(2)
        .max_blocking_threads(config.limits.tunnels.saturating_add(4))
        .thread_name("wire-relay")
        .enable_all()
        .build()
        .map_err(|e| WireError::Internal(format!("relay runtime: {e}")))?;
    let failed = |e: io::Error| WireError::Listen(format!("{}: {e}", config.listen));
    let std_listener = std::net::TcpListener::bind(config.listen).map_err(failed)?;
    std_listener.set_nonblocking(true).map_err(failed)?;
    let address = std_listener.local_addr().map_err(failed)?;
    let listener = {
        let _in = runtime.enter();
        TcpListener::from_std(std_listener).map_err(failed)?
    };
    let shared = Arc::new(Shared {
        config,
        resolve,
        log,
        open: Arc::default(),
        turned_away: Arc::default(),
        counts: Mutex::default(),
    });
    let (stop_tx, stop_rx) = watch::channel(false);
    runtime.spawn(accept_loop(listener, Arc::clone(&shared), stop_rx));
    Ok(Relay {
        runtime: Some(runtime),
        shared,
        stop_tx,
        address,
    })
}

impl Relay {
    /// Where the relay listens (the real port when port 0 was asked for).
    pub fn address(&self) -> SocketAddr {
        self.address
    }

    pub(crate) fn counts(&self) -> RelayCounts {
        *self
            .shared
            .counts
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Takes no new connection, ends every tunnel, joins the threads and says what was done.
    pub fn stop(mut self) -> RelayCounts {
        self.shutdown();
        self.counts()
    }

    fn shutdown(&mut self) {
        let Some(runtime) = self.runtime.take() else {
            return;
        };
        let _ = self.stop_tx.send(true);
        let deadline = Instant::now() + STOP_GRACE;
        while self.shared.open.used() > 0 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        runtime.shutdown_timeout(STOP_GRACE);
    }
}

impl Drop for Relay {
    fn drop(&mut self) {
        self.shutdown();
    }
}

async fn stopped(rx: &mut watch::Receiver<bool>) {
    while !*rx.borrow() {
        if rx.changed().await.is_err() {
            return;
        }
    }
}

async fn accept_loop(listener: TcpListener, shared: Arc<Shared>, stop: watch::Receiver<bool>) {
    let mut watcher = stop.clone();
    let most = shared.config.limits.tunnels;
    loop {
        match race(stopped(&mut watcher), listener.accept()).await {
            Either::First(()) => break,
            Either::Second(Ok((stream, peer))) => {
                // Not answered: it takes no tunnel and learns nothing.
                if !shared.config.from.contains(peer.ip()) {
                    shared.refused(Refusal::Stranger, None);
                    continue;
                }
                let _ = stream.set_nodelay(true);
                if let Some(slot) = shared.open.take(most) {
                    tokio::spawn(connection(Arc::clone(&shared), stream, slot, stop.clone()));
                } else {
                    shared.refused(Refusal::Busy, None);
                    if let Some(slot) = shared.turned_away.take(most) {
                        tokio::spawn(turn_away(stream, Refusal::Busy, slot));
                    }
                }
            }
            Either::Second(Err(_)) => sleep(Duration::from_millis(50)).await,
        }
    }
}

async fn turn_away(mut stream: TcpStream, why: Refusal, _slot: Slot) {
    answer_no(&mut stream, why).await;
}

async fn answer_no(stream: &mut TcpStream, why: Refusal) {
    let body = format!("{}\n", why.words());
    let text = format!(
        "HTTP/1.1 {}\r\ncontent-type: text/plain\r\ncontent-length: {}\r\n\
         connection: close\r\n\r\n{body}",
        why.status(),
        body.len()
    );
    let _ = timeout(DRAIN_TIME, async {
        stream.write_all(text.as_bytes()).await?;
        stream.shutdown().await?;
        let mut rest = [0u8; 1024];
        let mut drained = 0;
        while drained < DRAIN_BYTES {
            let n = stream.read(&mut rest).await?;
            if n == 0 {
                break;
            }
            drained += n;
        }
        io::Result::Ok(())
    })
    .await;
}

async fn connection(
    shared: Arc<Shared>,
    mut client: TcpStream,
    _slot: Slot,
    mut stop: watch::Receiver<bool>,
) {
    let opening = race(stopped(&mut stop), open(&shared, &mut client)).await;
    let Either::Second(Some(tunnel)) = opening else {
        return;
    };
    shared.count(|c| {
        c.opened += 1;
        c.open += 1;
    });
    let Tunnel {
        host,
        port,
        far,
        early,
    } = tunnel;
    (shared.log)(&format!("relay: opened {host}:{port}"));
    let sent = AtomicU64::new(0);
    let received = AtomicU64::new(0);
    let passing = pass(
        client,
        far,
        early,
        shared.config.limits.idle,
        &sent,
        &received,
    );
    let _ = race(stopped(&mut stop), passing).await;
    let (sent, received) = (sent.into_inner(), received.into_inner());
    // Said before it is counted, so whoever sees the count finds the line.
    (shared.log)(&format!(
        "relay: closed {host}:{port}, {sent} bytes out, {received} bytes back"
    ));
    shared.count(|c| {
        c.open = c.open.saturating_sub(1);
        c.sent += sent;
        c.received += received;
    });
}

/// A tunnel that was agreed to.
struct Tunnel {
    host: String,
    port: u16,
    far: TcpStream,
    /// What the client sent behind its request without waiting for the answer.
    early: Vec<u8>,
}

/// Reads the request, decides, connects and says yes. Every no is answered and counted here.
async fn open(shared: &Arc<Shared>, client: &mut TcpStream) -> Option<Tunnel> {
    let limits = shared.config.limits;
    let head = match timeout(limits.head_time, read_head(client, limits.head_bytes)).await {
        Ok(Ok(Some(head))) => Ok(head),
        // It left without asking for anything.
        Ok(Ok(None)) => return None,
        Ok(Err(why)) => Err(why),
        Err(_) => Err(Refusal::Slow),
    };
    let (why, to) = match head {
        Err(why) => (why, None),
        Ok((head, early)) => match parse_head(&head) {
            Err(why) => (why, None),
            Ok((host, port)) => match reach(shared, &host, port).await {
                Err(why) => (why, Some((host, port))),
                Ok(far) => {
                    let yes = client.write_all(b"HTTP/1.1 200 Connection established\r\n\r\n");
                    timeout(limits.head_time, yes).await.ok()?.ok()?;
                    return Some(Tunnel {
                        host,
                        port,
                        far,
                        early,
                    });
                }
            },
        },
    };
    shared.refused(why, to.as_ref().map(|(h, p)| (h.as_str(), *p)));
    answer_no(client, why).await;
    None
}

/// The head up to its empty line, and whatever came after it. `None`: nothing was sent.
async fn read_head(
    client: &mut TcpStream,
    most: usize,
) -> Result<Option<(Vec<u8>, Vec<u8>)>, Refusal> {
    let mut data = Vec::new();
    let mut piece = [0u8; 1024];
    loop {
        let n = client
            .read(&mut piece)
            .await
            .map_err(|_| Refusal::BadRequest)?;
        if n == 0 {
            return if data.is_empty() {
                Ok(None)
            } else {
                Err(Refusal::BadRequest)
            };
        }
        data.extend_from_slice(&piece[..n]);
        if let Some(at) = data.windows(4).position(|w| w == b"\r\n\r\n") {
            let end = at + 4;
            if end > most {
                return Err(Refusal::TooLarge);
            }
            let early = data.split_off(end);
            return Ok(Some((data, early)));
        }
        if data.len() >= most {
            return Err(Refusal::TooLarge);
        }
    }
}

/// Checks the list, looks the name up once, checks what came back and connects to that.
async fn reach(shared: &Arc<Shared>, host: &str, port: u16) -> Result<TcpStream, Refusal> {
    let allow = &shared.config.allow;
    if !allow.iter().any(|(h, _)| h == host) {
        return Err(Refusal::Host);
    }
    if !allow.iter().any(|(h, p)| h == host && *p == port) {
        return Err(Refusal::Port);
    }
    let wait = shared.config.limits.connect;
    let (resolve, name) = (Arc::clone(&shared.resolve), host.to_string());
    let lookup = tokio::task::spawn_blocking(move || resolve(&name, port));
    let found = timeout(wait, lookup)
        .await
        .map_err(|_| Refusal::ConnectTimeout)?
        .map_err(|_| Refusal::Unreachable)?
        .map_err(|_| Refusal::Unreachable)?;
    if !shared.config.allow_private && !found.iter().all(|a| is_public(a.ip())) {
        return Err(Refusal::Private);
    }
    connect_to_one(&found, wait).await
}

/// The first of the addresses that answers. Each gets its share of the time that is left, so one
/// that never answers does not use up the time of those behind it.
async fn connect_to_one(found: &[SocketAddr], wait: Duration) -> Result<TcpStream, Refusal> {
    let until = Instant::now() + wait;
    let mut why = Refusal::Unreachable;
    for (at, address) in found.iter().enumerate() {
        let left = u32::try_from(found.len() - at).unwrap_or(u32::MAX);
        let share = until.saturating_duration_since(Instant::now()) / left;
        match timeout(share, TcpStream::connect(*address)).await {
            Ok(Ok(far)) => {
                let _ = far.set_nodelay(true);
                return Ok(far);
            }
            Ok(Err(_)) => {}
            Err(_) => why = Refusal::ConnectTimeout,
        }
    }
    Err(why)
}

/// When a byte last moved in a tunnel.
struct Activity(Mutex<Instant>);

impl Activity {
    fn touch(&self) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Instant::now();
    }

    async fn silent_for(&self, idle: Duration) {
        loop {
            let last = *self.0.lock().unwrap_or_else(PoisonError::into_inner);
            let Some(left) = idle.checked_sub(last.elapsed()) else {
                return;
            };
            sleep(left).await;
        }
    }
}

/// Passes bytes both ways until both sides have ended, one fails, or the tunnel goes quiet. A
/// side that ends its sending is passed on as such, and the other direction goes on.
async fn pass(
    client: TcpStream,
    far: TcpStream,
    early: Vec<u8>,
    idle: Duration,
    sent: &AtomicU64,
    received: &AtomicU64,
) {
    let (mut from_client, mut to_client) = client.into_split();
    let (mut from_far, mut to_far) = far.into_split();
    let last = Activity(Mutex::new(Instant::now()));
    let out = async {
        send(&mut to_far, &early, idle).await?;
        sent.fetch_add(early.len() as u64, Ordering::Relaxed);
        pump(&mut from_client, &mut to_far, idle, &last, sent).await
    };
    let back = pump(&mut from_far, &mut to_client, idle, &last, received);
    let both = async {
        let mut out = Box::pin(out);
        let mut back = Box::pin(back);
        match race(&mut out, &mut back).await {
            Either::First(Ok(())) => back.await,
            Either::Second(Ok(())) => out.await,
            Either::First(failed) | Either::Second(failed) => failed,
        }
    };
    let _ = race(both, last.silent_for(idle)).await;
}

async fn send(to: &mut (impl AsyncWrite + Unpin), data: &[u8], idle: Duration) -> io::Result<()> {
    timeout(idle, to.write_all(data))
        .await
        .map_err(|_| io::Error::from(io::ErrorKind::TimedOut))?
}

async fn pump(
    from: &mut (impl AsyncRead + Unpin),
    to: &mut (impl AsyncWrite + Unpin),
    idle: Duration,
    last: &Activity,
    count: &AtomicU64,
) -> io::Result<()> {
    let mut piece = vec![0u8; PIECE];
    loop {
        let n = from.read(&mut piece).await?;
        if n == 0 {
            // The other side may be gone already; there is nothing to tell it then.
            let _ = timeout(idle, to.shutdown()).await;
            return Ok(());
        }
        last.touch();
        send(to, &piece[..n], idle).await?;
        last.touch();
        count.fetch_add(n as u64, Ordering::Relaxed);
    }
}
