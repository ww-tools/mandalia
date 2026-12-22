//! The event stream. Each listener has a thread that reads the audit events from the store,
//! from the last one it sent, so nothing is kept in memory for a slow reader: when the
//! listener takes nothing for too long it is cut, and it comes back with `Last-Event-ID`.

use crate::dispatch::App;
use crate::error::ApiError;
use crate::views::{about, sentence};
use serde_json::json;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, SyncSender, TrySendError, sync_channel};
use std::time::{Duration, Instant};
use store::{EventQuery, Order, StoredEvent};

/// Frames waiting to be written, at most.
const WAITING: usize = 32;
const PAGE: usize = 100;
/// Listeners at once.
const LISTENERS: usize = 16;
const LOOK_EVERY: Duration = Duration::from_millis(100);
const KEEP_ALIVE: Duration = Duration::from_secs(15);

/// Puts a frame in the queue, waiting up to `stall` for room. `false` when the listener is
/// gone or takes nothing.
fn push(
    to: &SyncSender<Vec<u8>>,
    frame: Vec<u8>,
    stall: Duration,
    stop: &dyn Fn() -> bool,
) -> bool {
    let start = Instant::now();
    let mut frame = frame;
    loop {
        match to.try_send(frame) {
            Ok(()) => return true,
            Err(TrySendError::Disconnected(_)) => return false,
            Err(TrySendError::Full(back)) => {
                if stop() || start.elapsed() >= stall {
                    return false;
                }
                frame = back;
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    }
}

fn frame(app: &App, event: &StoredEvent) -> Vec<u8> {
    let e = &event.event;
    let about = app.engine.read(|s| about(s, &e.stream, &e.payload));
    let mut data = json!({
        "seq": event.seq,
        "kind": e.kind,
        "stream": e.stream,
        "at": e.at.to_rfc3339(),
        "summary": sentence(&e.kind),
    });
    let ids = [
        ("ticket", about.ticket.map(|t| t.to_string())),
        ("run", about.run.map(|r| r.to_string())),
        ("step", about.step.map(|s| s.to_string())),
        ("attempt", about.attempt.map(|a| a.to_string())),
    ];
    for (name, id) in ids {
        if let Some(id) = id {
            data[name] = id.into();
        }
    }
    format!("id: {}\ndata: {data}\n\n", event.seq).into_bytes()
}

/// The number of the newest event (0 when there is none).
pub fn newest(app: &App) -> Result<u64, ApiError> {
    let query = EventQuery {
        order: Order::Newest,
        ..EventQuery::default()
    };
    let page = app.engine.read_store(|s| s.events(&query, None, 1))?;
    Ok(page.items.first().map_or(0, |e| e.seq))
}

struct Slot(Arc<App>);

impl Drop for Slot {
    fn drop(&mut self) {
        self.0.streams.fetch_sub(1, Ordering::SeqCst);
    }
}

fn feed(app: &App, to: &SyncSender<Vec<u8>>, mut cursor: u64) {
    let stall = app.config.stream_stall;
    let stop = || app.stopping();
    let mut tick = app.engine.last_tick().map(|t| t.tick);
    let mut spoke = Instant::now();
    while !app.stopping() {
        let query = EventQuery::default();
        let Ok(page) = app
            .engine
            .read_store(|s| s.events(&query, Some(cursor), PAGE))
        else {
            return;
        };
        let more = page.next.is_some();
        for event in &page.items {
            if !push(to, frame(app, event), stall, &stop) {
                return;
            }
            cursor = event.seq;
            spoke = Instant::now();
        }
        if more {
            continue;
        }
        if let Some(report) = app.engine.last_tick()
            && Some(report.tick) != tick
        {
            tick = Some(report.tick);
            let data = json!({ "seq": cursor, "at": report.at.to_rfc3339() });
            if !push(
                to,
                format!("event: tick\ndata: {data}\n\n").into_bytes(),
                stall,
                &stop,
            ) {
                return;
            }
            spoke = Instant::now();
        }
        if spoke.elapsed() >= KEEP_ALIVE {
            // A comment line: it finds out whether anyone is still there.
            if !push(to, b":\n\n".to_vec(), stall, &stop) {
                return;
            }
            spoke = Instant::now();
        }
        app.wait(LOOK_EVERY);
    }
}

/// Starts a listener's stream after `last`, or from now when none is given.
pub fn open(app: &App, last: Option<u64>) -> Result<Receiver<Vec<u8>>, ApiError> {
    // A number from before a restore could be ahead of the records; it must not mute the stream.
    let end = newest(app)?;
    let cursor = last.map_or(end, |l| l.min(end));
    if app.streams.fetch_add(1, Ordering::SeqCst) >= LISTENERS {
        app.streams.fetch_sub(1, Ordering::SeqCst);
        return Err(ApiError::new(
            503,
            "kernel_not_ready",
            "Too many windows are listening.",
        ));
    }
    let slot = Slot(
        app.shared()
            .ok_or_else(|| ApiError::server("The stream could not be started."))?,
    );
    let (to, from) = sync_channel(WAITING);
    // Sent at once, so that the listener knows it is connected.
    let _ = to.try_send(b": connected\n\n".to_vec());
    std::thread::Builder::new()
        .name("api-stream".to_string())
        .spawn(move || feed(&slot.0, &to, cursor))
        .map_err(|_| ApiError::server("The stream could not be started."))?;
    Ok(from)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reader_that_takes_nothing_is_cut_and_the_queue_stays_bounded() {
        let (to, from) = sync_channel(WAITING);
        let stall = Duration::from_millis(50);
        let mut sent = 0;
        while push(&to, vec![0; 10], stall, &|| false) {
            sent += 1;
            assert!(sent <= WAITING, "more than the queue holds was taken");
        }
        assert_eq!(sent, WAITING);
        drop(from);
        assert!(!push(&to, vec![], stall, &|| false));
    }
}
