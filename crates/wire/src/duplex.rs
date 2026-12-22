//! A connection taken over from HTTP ("upgrade"), read and written at the same time.

use crate::client::{Client, Inner};
use crate::dial::{chain, headers_from, read_capped};
use crate::error::WireError;
use crate::types::{Outgoing, Reply, Target};
use hyper::upgrade::Upgraded;
use hyper_util::rt::TokioIo;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt, ReadHalf, WriteHalf};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tokio::time::timeout;

/// Pieces that may wait in each direction before the sender waits.
const WAITING: usize = 16;
const PIECE: usize = 8 * 1024;

/// What an upgrade request led to.
#[derive(Debug)]
pub enum Upgrade {
    /// The other side switched over: the connection is now ours, both ways.
    Open(Duplex),
    /// It answered in the ordinary way instead.
    Refused(Reply),
}

/// What [`Duplex::next_piece`] found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Piece {
    Bytes(Vec<u8>),
    /// Nothing arrived in the time given; the connection is still open.
    Quiet,
    /// The other side has closed; nothing more will come.
    Ended,
}

/// The reading side of a taken-over connection. Dropping it closes the connection.
pub struct Duplex {
    incoming: mpsc::Receiver<Result<Vec<u8>, WireError>>,
    outgoing: DuplexSender,
    tasks: [JoinHandle<()>; 2],
    client: Arc<Inner>,
}

impl std::fmt::Debug for Duplex {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Duplex").finish_non_exhaustive()
    }
}

impl Drop for Duplex {
    fn drop(&mut self) {
        for task in &self.tasks {
            task.abort();
        }
    }
}

/// The writing side. Cheap to clone, and usable from another thread while the reading side
/// waits. What is sent through it is never part of an error or a debug text.
#[derive(Clone)]
pub struct DuplexSender {
    to_peer: mpsc::Sender<Vec<u8>>,
}

impl std::fmt::Debug for DuplexSender {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DuplexSender").finish_non_exhaustive()
    }
}

impl DuplexSender {
    /// Queues bytes for the other side. An error means the connection is closed.
    pub fn send(&self, bytes: &[u8]) -> Result<(), WireError> {
        self.to_peer
            .blocking_send(bytes.to_vec())
            .map_err(|_| WireError::Remote("the connection is closed".to_string()))
    }
}

impl Duplex {
    pub fn sender(&self) -> DuplexSender {
        self.outgoing.clone()
    }

    /// The next bytes from the other side, waiting at most `wait`.
    pub fn next_piece(&mut self, wait: Duration) -> Result<Piece, WireError> {
        let incoming = &mut self.incoming;
        let got = self
            .client
            .rt
            .block_on(async { timeout(wait, incoming.recv()).await });
        match got {
            Err(_) => Ok(Piece::Quiet),
            Ok(None) => Ok(Piece::Ended),
            Ok(Some(Ok(bytes))) => Ok(Piece::Bytes(bytes)),
            Ok(Some(Err(e))) => Err(e),
        }
    }
}

async fn read_all(
    mut from: ReadHalf<TokioIo<Upgraded>>,
    into: mpsc::Sender<Result<Vec<u8>, WireError>>,
) {
    let mut buffer = [0_u8; PIECE];
    loop {
        match from.read(&mut buffer).await {
            Ok(0) => break,
            Ok(n) => {
                let piece = buffer.get(..n).unwrap_or_default().to_vec();
                if into.send(Ok(piece)).await.is_err() {
                    break;
                }
            }
            Err(e) => {
                let _ = into.send(Err(WireError::Remote(e.to_string()))).await;
                break;
            }
        }
    }
}

/// Ends, and so refuses further input, at the first write that fails or stalls for `stall`.
async fn write_all(
    mut to: WriteHalf<TokioIo<Upgraded>>,
    mut from: mpsc::Receiver<Vec<u8>>,
    stall: Duration,
) {
    while let Some(bytes) = from.recv().await {
        let sent = timeout(stall, async {
            to.write_all(&bytes).await?;
            to.flush().await
        });
        if !matches!(sent.await, Ok(Ok(()))) {
            break;
        }
    }
}

impl Client {
    /// Sends a request that asks to take the connection over (the caller sets the
    /// `connection` and `upgrade` headers). The client's `total` limit bounds the answer and
    /// each write; reading has no limit but the one given to [`Duplex::next_piece`].
    pub fn upgrade(&self, target: &Target, request: Outgoing) -> Result<Upgrade, WireError> {
        let inner = &self.inner;
        let call = async {
            let mut answer = inner
                .dialer
                .dispatch(
                    target,
                    &request.method,
                    &request.path,
                    &request.headers,
                    request.body,
                )
                .await?;
            if answer.status() != hyper::StatusCode::SWITCHING_PROTOCOLS {
                let (parts, body) = answer.into_parts();
                let body = read_capped(body, inner.limits.response_bytes).await?;
                return Ok(Err(Reply {
                    status: parts.status.as_u16(),
                    headers: headers_from(&parts.headers),
                    body,
                }));
            }
            let taken = hyper::upgrade::on(&mut answer)
                .await
                .map_err(|e| WireError::Remote(chain(&e)))?;
            Ok::<_, WireError>(Ok(taken))
        };
        let answered = inner.rt.block_on(async {
            timeout(inner.limits.total, call)
                .await
                .map_err(|_| WireError::Timeout("waiting for the connection to be handed over"))?
        })?;
        let taken = match answered {
            Ok(taken) => taken,
            Err(reply) => return Ok(Upgrade::Refused(reply)),
        };
        let (read, write) = tokio::io::split(TokioIo::new(taken));
        let (from_peer, incoming) = mpsc::channel(WAITING);
        let (to_peer, outgoing) = mpsc::channel(WAITING);
        let tasks = [
            inner.rt.spawn(read_all(read, from_peer)),
            inner
                .rt
                .spawn(write_all(write, outgoing, inner.limits.total)),
        ];
        Ok(Upgrade::Open(Duplex {
            incoming,
            outgoing: DuplexSender { to_peer },
            tasks,
            client: Arc::clone(inner),
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::*;
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};

    const WAIT: Duration = Duration::from_secs(5);
    const SWITCH: &[u8] = b"HTTP/1.1 101 UPGRADED\r\nConnection: Upgrade\r\nUpgrade: tcp\r\n\r\n";

    /// A peer that reads the request and then does as told.
    fn peer(
        then: impl FnOnce(TcpStream) + Send + 'static,
    ) -> (Target, std::thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let thread = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let (head, _) = read_head(&mut stream, WAIT);
            assert!(head.to_ascii_lowercase().contains("upgrade: tcp"), "{head}");
            then(stream);
        });
        (Target::http("127.0.0.1", port), thread)
    }

    fn ask(target: &Target) -> Upgrade {
        let mut request = Outgoing::get("/attach");
        request.headers.add("connection", "Upgrade");
        request.headers.add("upgrade", "tcp");
        client().upgrade(target, request).unwrap()
    }

    fn open(target: &Target) -> Duplex {
        match ask(target) {
            Upgrade::Open(duplex) => duplex,
            Upgrade::Refused(reply) => panic!("refused: {}", reply.status),
        }
    }

    fn all(duplex: &mut Duplex) -> Vec<u8> {
        let mut got = Vec::new();
        loop {
            match duplex.next_piece(WAIT).unwrap() {
                Piece::Bytes(bytes) => got.extend(bytes),
                Piece::Ended => return got,
                Piece::Quiet => panic!("silent after {got:?}"),
            }
        }
    }

    #[test]
    fn output_arrives_whole_however_it_is_split() {
        let said = b"open this link: https://example.test/a\r\ncode: ";
        for cut in 0..=said.len() {
            let (target, thread) = peer(move |mut s| {
                // The first bytes of output travel with the answer's head.
                let mut first = SWITCH.to_vec();
                first.extend_from_slice(&said[..cut]);
                s.write_all(&first).unwrap();
                s.write_all(&said[cut..]).unwrap();
            });
            assert_eq!(all(&mut open(&target)), said, "cut at {cut}");
            thread.join().unwrap();
        }
    }

    #[test]
    fn input_goes_while_output_comes_and_quiet_is_not_the_end() {
        let (target, thread) = peer(|mut s| {
            s.write_all(SWITCH).unwrap();
            s.write_all(b"code? ").unwrap();
            let mut typed = [0_u8; 7];
            s.read_exact(&mut typed).unwrap();
            assert_eq!(&typed, b"canary\n");
            s.write_all(b"ok").unwrap();
        });
        let mut duplex = open(&target);
        assert_eq!(
            duplex.next_piece(WAIT).unwrap(),
            Piece::Bytes(b"code? ".to_vec())
        );
        assert_eq!(
            duplex.next_piece(Duration::from_millis(50)).unwrap(),
            Piece::Quiet
        );
        let input = duplex.sender();
        assert!(!format!("{input:?}{duplex:?}").contains("canary"));
        std::thread::spawn(move || input.send(b"canary\n").unwrap())
            .join()
            .unwrap();
        assert_eq!(all(&mut duplex), b"ok");
        thread.join().unwrap();
    }

    #[test]
    fn a_peer_that_closes_first_ends_the_output_and_then_refuses_input() {
        let (target, thread) = peer(|mut s| s.write_all(SWITCH).unwrap());
        let mut duplex = open(&target);
        thread.join().unwrap();
        assert_eq!(duplex.next_piece(WAIT).unwrap(), Piece::Ended);
        let input = duplex.sender();
        assert!(until(WAIT, || input.send(b"late").is_err()));
    }

    #[test]
    fn dropping_the_reading_side_closes_the_connection() {
        let (target, thread) = peer(|mut s| {
            s.write_all(SWITCH).unwrap();
            let (_, closed) = drain(&mut s, WAIT);
            assert!(closed);
        });
        let duplex = open(&target);
        let input = duplex.sender();
        drop(duplex);
        thread.join().unwrap();
        assert!(until(WAIT, || input.send(b"late").is_err()));
    }

    #[test]
    fn an_ordinary_answer_is_handed_back_as_a_refusal() {
        let (target, thread) = peer(|mut s| {
            s.write_all(b"HTTP/1.1 404 Not Found\r\ncontent-length: 4\r\n\r\ngone")
                .unwrap();
        });
        let Upgrade::Refused(reply) = ask(&target) else {
            panic!("it switched");
        };
        assert_eq!((reply.status, reply.body.as_slice()), (404, &b"gone"[..]));
        thread.join().unwrap();
    }
}
