//! The blocking client. Every call blocks the calling thread; call it from an ordinary thread
//! or from a server handler, never from inside an async task.

use crate::dial::{Dialer, chain, headers_from, read_capped, tls_config};
use crate::error::WireError;
use crate::io::{Either, race};
use crate::types::{ClientLimits, Headers, Outgoing, Reply, Target};
use http_body_util::BodyExt;
use hyper::body::Incoming;
use std::sync::Arc;
use std::time::Duration;
use tokio::runtime::{Builder, Runtime};
use tokio::sync::mpsc;
use tokio::time::timeout;

pub(crate) struct Inner {
    pub(crate) rt: Runtime,
    pub(crate) dialer: Dialer,
    pub(crate) limits: ClientLimits,
}

/// A client. Cheap to clone; clones share one small runtime. Secure connections check the
/// certificate against the bundled public roots and TLS 1.2 or 1.3 only; there is no way to
/// switch the check off.
#[derive(Clone)]
pub struct Client {
    pub(crate) inner: Arc<Inner>,
}

impl std::fmt::Debug for Client {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Client")
            .field("limits", &self.inner.limits)
            .finish()
    }
}

impl Client {
    /// A client with the bundled public roots.
    pub fn new(limits: ClientLimits) -> Result<Self, WireError> {
        Self::build(limits, tls_config(None)?)
    }

    /// Tests only: trust one given root (DER) and nothing else.
    #[cfg(test)]
    pub(crate) fn with_root(limits: ClientLimits, root_der: Vec<u8>) -> Result<Self, WireError> {
        Self::build(
            limits,
            tls_config(Some(rustls::pki_types::CertificateDer::from(root_der)))?,
        )
    }

    fn build(limits: ClientLimits, tls: rustls::ClientConfig) -> Result<Self, WireError> {
        let rt = Builder::new_multi_thread()
            .worker_threads(1)
            .max_blocking_threads(4)
            .thread_name("wire-client")
            .enable_all()
            .build()
            .map_err(|e| WireError::Internal(format!("client runtime: {e}")))?;
        let dialer = {
            let _in = rt.enter();
            Dialer::new(limits.connect, tls)
        };
        Ok(Self {
            inner: Arc::new(Inner { rt, dialer, limits }),
        })
    }

    /// Sends one request and returns the whole answer (up to `response_bytes`).
    pub fn send(&self, target: &Target, request: Outgoing) -> Result<Reply, WireError> {
        let inner = &self.inner;
        let call = async {
            let resp = inner
                .dialer
                .dispatch(
                    target,
                    &request.method,
                    &request.path,
                    &request.headers,
                    request.body,
                )
                .await?;
            let (parts, body) = resp.into_parts();
            let body = read_capped(body, inner.limits.response_bytes).await?;
            Ok(Reply {
                status: parts.status.as_u16(),
                headers: headers_from(&parts.headers),
                body,
            })
        };
        inner.rt.block_on(async {
            match timeout(inner.limits.total, call).await {
                Ok(r) => r,
                Err(_) => Err(WireError::Timeout("waiting for the answer")),
            }
        })
    }

    /// Sends one request and returns as soon as the answer starts; the body is read piece by piece.
    pub fn open(&self, target: &Target, request: Outgoing) -> Result<StreamReply, WireError> {
        let inner = &self.inner;
        let head = async {
            let resp = inner
                .dialer
                .dispatch(
                    target,
                    &request.method,
                    &request.path,
                    &request.headers,
                    request.body,
                )
                .await?;
            Ok::<_, WireError>(resp)
        };
        let resp = inner.rt.block_on(async {
            match timeout(inner.limits.total, head).await {
                Ok(r) => r,
                Err(_) => Err(WireError::Timeout("waiting for the answer to start")),
            }
        })?;
        let (parts, mut body) = resp.into_parts();
        let (tx, rx) = mpsc::channel::<Result<Vec<u8>, WireError>>(16);
        let idle = inner.limits.stream_idle;
        inner.rt.spawn(async move {
            loop {
                let next = next_piece(&mut body, idle, &tx).await;
                match next {
                    Pump::Chunk(bytes) => {
                        if tx.send(Ok(bytes)).await.is_err() {
                            break;
                        }
                    }
                    Pump::Skip => {}
                    Pump::End | Pump::Gone => break,
                    Pump::Failed(e) => {
                        let _ = tx.send(Err(e)).await;
                        break;
                    }
                }
            }
        });
        Ok(StreamReply {
            status: parts.status.as_u16(),
            headers: headers_from(&parts.headers),
            rx,
            buf: Vec::new(),
            ended: false,
            line_cap: inner.limits.response_bytes,
            _client: Arc::clone(&self.inner),
        })
    }
}

enum Pump {
    Chunk(Vec<u8>),
    Skip,
    End,
    Gone,
    Failed(WireError),
}

async fn next_piece(
    body: &mut Incoming,
    idle: Duration,
    tx: &mpsc::Sender<Result<Vec<u8>, WireError>>,
) -> Pump {
    match race(tx.closed(), timeout(idle, body.frame())).await {
        Either::First(()) => Pump::Gone,
        Either::Second(Err(_)) => Pump::Failed(WireError::Timeout(
            "waiting for the next piece of the answer",
        )),
        Either::Second(Ok(None)) => Pump::End,
        Either::Second(Ok(Some(Err(e)))) => Pump::Failed(WireError::Remote(chain(&e))),
        Either::Second(Ok(Some(Ok(frame)))) => match frame.into_data() {
            Ok(data) => Pump::Chunk(data.to_vec()),
            Err(_) => Pump::Skip,
        },
    }
}

/// An answer whose body is still arriving.
pub struct StreamReply {
    pub status: u16,
    pub headers: Headers,
    rx: mpsc::Receiver<Result<Vec<u8>, WireError>>,
    buf: Vec<u8>,
    ended: bool,
    /// Longest line `next_line` will gather before it gives up.
    line_cap: usize,
    _client: Arc<Inner>,
}

impl std::fmt::Debug for StreamReply {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StreamReply")
            .field("status", &self.status)
            .field("headers", &self.headers)
            .finish()
    }
}

impl StreamReply {
    /// The next piece of the body, or `None` at the end. Blocks until one arrives.
    pub fn next_chunk(&mut self) -> Result<Option<Vec<u8>>, WireError> {
        if !self.buf.is_empty() {
            return Ok(Some(std::mem::take(&mut self.buf)));
        }
        if self.ended {
            return Ok(None);
        }
        match self.rx.blocking_recv() {
            Some(Ok(bytes)) => Ok(Some(bytes)),
            Some(Err(e)) => {
                self.ended = true;
                Err(e)
            }
            None => {
                self.ended = true;
                Ok(None)
            }
        }
    }

    /// The next line of the body without its line end, or `None` at the end. A line longer than
    /// `ClientLimits::response_bytes` is an error (`TooLarge`), so a peer cannot fill memory.
    pub fn next_line(&mut self) -> Result<Option<String>, WireError> {
        loop {
            if let Some(at) = self.buf.iter().position(|b| *b == b'\n') {
                let mut line: Vec<u8> = self.buf.drain(..=at).collect();
                line.pop();
                if line.last() == Some(&b'\r') {
                    line.pop();
                }
                return Ok(Some(String::from_utf8_lossy(&line).into_owned()));
            }
            if self.buf.len() > self.line_cap {
                self.buf.clear();
                self.ended = true;
                return Err(WireError::TooLarge(self.line_cap));
            }
            if self.ended {
                if self.buf.is_empty() {
                    return Ok(None);
                }
                let rest = std::mem::take(&mut self.buf);
                return Ok(Some(String::from_utf8_lossy(&rest).into_owned()));
            }
            match self.rx.blocking_recv() {
                Some(Ok(bytes)) => self.buf.extend_from_slice(&bytes),
                Some(Err(e)) => {
                    self.ended = true;
                    return Err(e);
                }
                None => self.ended = true,
            }
        }
    }
}
