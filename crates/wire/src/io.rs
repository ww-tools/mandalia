//! Small pieces of plumbing shared by the server and the client: a counter of slots, a race of
//! two futures, and a stream wrapper that closes silent or stalled peers.

use std::future::{Future, poll_fn};
use std::io;
use std::pin::{Pin, pin};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::task::{Context, Poll};
use std::time::{Duration, Instant};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::time::{Sleep, sleep};

/// Anything a connection can be made of.
pub(crate) trait Io: AsyncRead + AsyncWrite + Unpin + Send + 'static {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send + 'static> Io for T {}
pub(crate) type BoxIo = Box<dyn Io>;

/// Which of two futures finished first.
pub(crate) enum Either<A, B> {
    First(A),
    Second(B),
}

/// Runs both until one finishes and drops the other.
pub(crate) async fn race<A: Future, B: Future>(a: A, b: B) -> Either<A::Output, B::Output> {
    let mut a = pin!(a);
    let mut b = pin!(b);
    poll_fn(|cx| {
        if let Poll::Ready(v) = a.as_mut().poll(cx) {
            return Poll::Ready(Either::First(v));
        }
        if let Poll::Ready(v) = b.as_mut().poll(cx) {
            return Poll::Ready(Either::Second(v));
        }
        Poll::Pending
    })
    .await
}

/// A count with a ceiling. `take` hands out a slot or refuses; dropping the slot gives it back.
#[derive(Debug, Default)]
pub(crate) struct Counter {
    used: AtomicUsize,
    /// Slots that were dropped while a thread was panicking.
    panics: AtomicUsize,
}

impl Counter {
    pub(crate) fn take(self: &Arc<Self>, ceiling: usize) -> Option<Slot> {
        self.used
            .try_update(Ordering::AcqRel, Ordering::Acquire, |n| {
                (n < ceiling).then_some(n + 1)
            })
            .ok()
            .map(|_| Slot {
                counter: Arc::clone(self),
            })
    }

    pub(crate) fn used(&self) -> usize {
        self.used.load(Ordering::Acquire)
    }

    #[cfg(test)]
    pub(crate) fn panics(&self) -> usize {
        self.panics.load(Ordering::Acquire)
    }
}

/// One taken slot of a [`Counter`].
#[derive(Debug)]
pub(crate) struct Slot {
    counter: Arc<Counter>,
}

impl Drop for Slot {
    fn drop(&mut self) {
        if std::thread::panicking() {
            self.counter.panics.fetch_add(1, Ordering::AcqRel);
        }
        self.counter.used.fetch_sub(1, Ordering::AcqRel);
    }
}

/// What the stream wrapper needs to know about its connection.
#[derive(Debug, Default)]
pub(crate) struct ConnState {
    /// Requests being answered (handler running or body streaming). While above zero the wrapper
    /// does not time reads out; the service has its own clocks then.
    pub(crate) inflight: AtomicUsize,
    /// True once bytes of a request arrived and its head is not complete yet.
    pub(crate) mid_request: AtomicBool,
    /// Bytes read from the peers of the whole server.
    pub(crate) received: Arc<AtomicU64>,
}

/// Wraps a stream: a read that waits too long, and a write that stalls too long, fail with
/// `TimedOut`. This is what closes silent peers, slow peers and stuck readers.
pub(crate) struct Guarded<T> {
    inner: T,
    state: Arc<ConnState>,
    read: Duration,
    idle: Duration,
    write: Duration,
    read_timer: Option<Pin<Box<Sleep>>>,
    /// When the first byte of the request in progress arrived; the whole head must be in by then plus `read`.
    head_started: Option<Instant>,
    write_timer: Option<Pin<Box<Sleep>>>,
}

impl<T> Guarded<T> {
    pub(crate) fn new(
        inner: T,
        state: Arc<ConnState>,
        read: Duration,
        idle: Duration,
        write: Duration,
    ) -> Self {
        Self {
            inner,
            state,
            read,
            idle,
            write,
            read_timer: None,
            head_started: None,
            write_timer: None,
        }
    }
}

fn timed_out(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::TimedOut, what.to_string())
}

impl<T: AsyncRead + Unpin> AsyncRead for Guarded<T> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let me = &mut *self;
        let before = buf.filled().len();
        match Pin::new(&mut me.inner).poll_read(cx, buf) {
            Poll::Ready(r) => {
                me.read_timer = None;
                me.state
                    .received
                    .fetch_add((buf.filled().len() - before) as u64, Ordering::AcqRel);
                let got = matches!(r, Ok(()))
                    && buf.filled().len() > before
                    && me.state.inflight.load(Ordering::Acquire) == 0;
                if got
                    && (!me.state.mid_request.swap(true, Ordering::AcqRel)
                        || me.head_started.is_none())
                {
                    me.head_started = Some(Instant::now());
                }
                Poll::Ready(r)
            }
            Poll::Pending => {
                if me.state.inflight.load(Ordering::Acquire) > 0 {
                    me.read_timer = None;
                    return Poll::Pending;
                }
                let wait = if me.state.mid_request.load(Ordering::Acquire) {
                    let began = *me.head_started.get_or_insert_with(Instant::now);
                    me.read.saturating_sub(began.elapsed())
                } else {
                    me.head_started = None;
                    me.idle
                };
                let timer = me.read_timer.get_or_insert_with(|| Box::pin(sleep(wait)));
                if timer.as_mut().poll(cx).is_ready() {
                    me.read_timer = None;
                    return Poll::Ready(Err(timed_out("the peer was silent")));
                }
                Poll::Pending
            }
        }
    }
}

impl<T: AsyncWrite + Unpin> Guarded<T> {
    fn guard_write<R>(
        &mut self,
        cx: &mut Context<'_>,
        r: Poll<io::Result<R>>,
    ) -> Poll<io::Result<R>> {
        match r {
            Poll::Ready(v) => {
                self.write_timer = None;
                Poll::Ready(v)
            }
            Poll::Pending => {
                let wait = self.write;
                let timer = self
                    .write_timer
                    .get_or_insert_with(|| Box::pin(sleep(wait)));
                if timer.as_mut().poll(cx).is_ready() {
                    self.write_timer = None;
                    return Poll::Ready(Err(timed_out("the peer stopped taking data")));
                }
                Poll::Pending
            }
        }
    }
}

impl<T: AsyncWrite + Unpin> AsyncWrite for Guarded<T> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        data: &[u8],
    ) -> Poll<io::Result<usize>> {
        let me = &mut *self;
        let r = Pin::new(&mut me.inner).poll_write(cx, data);
        me.guard_write(cx, r)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let me = &mut *self;
        let r = Pin::new(&mut me.inner).poll_flush(cx);
        me.guard_write(cx, r)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let me = &mut *self;
        let r = Pin::new(&mut me.inner).poll_shutdown(cx);
        me.guard_write(cx, r)
    }

    fn poll_write_vectored(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bufs: &[io::IoSlice<'_>],
    ) -> Poll<io::Result<usize>> {
        let me = &mut *self;
        let r = Pin::new(&mut me.inner).poll_write_vectored(cx, bufs);
        me.guard_write(cx, r)
    }

    fn is_write_vectored(&self) -> bool {
        self.inner.is_write_vectored()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_counter_refuses_past_its_ceiling_and_gives_slots_back() {
        let c = Arc::new(Counter::default());
        let a = c.take(2);
        let b = c.take(2);
        assert!(a.is_some() && b.is_some());
        assert!(c.take(2).is_none());
        assert_eq!(c.used(), 2);
        drop(a);
        assert_eq!(c.used(), 1);
        assert!(c.take(2).is_some());
    }

    #[test]
    fn a_slot_dropped_by_a_panic_is_counted_and_still_released() {
        let c = Arc::new(Counter::default());
        let c2 = Arc::clone(&c);
        let r = std::thread::spawn(move || {
            let _slot = c2.take(1);
            let v: Vec<u8> = Vec::new();
            let _ = v[3];
        })
        .join();
        assert!(r.is_err());
        assert_eq!(c.used(), 0);
        assert_eq!(c.panics(), 1);
    }
}
