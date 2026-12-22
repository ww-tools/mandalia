//! A child program with a time limit and a cap on what it may print.

use std::io::{Read, Write};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

pub(crate) struct Finished {
    /// `None` when a signal ended it.
    pub code: Option<i32>,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum ProcError {
    Start(String),
    TimedOut,
    TooMuch,
}

/// Reads to the end, keeping at most `cap` bytes; says whether there was more.
fn drain(mut from: impl Read, cap: usize) -> (Vec<u8>, bool) {
    let mut kept = Vec::new();
    let mut piece = [0_u8; 8192];
    let mut over = false;
    loop {
        match from.read(&mut piece) {
            Ok(0) | Err(_) => return (kept, over),
            Ok(n) if kept.len() + n <= cap => kept.extend_from_slice(&piece[..n]),
            Ok(_) => over = true,
        }
    }
}

fn reader(from: Option<impl Read + Send + 'static>, cap: usize) -> mpsc::Receiver<(Vec<u8>, bool)> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let read = from.map_or_else(Default::default, |f| drain(f, cap));
        let _ = tx.send(read);
    });
    rx
}

/// Runs a program and hands what it prints to `on`, a piece at a time, so that nothing of it
/// is kept. Answers with its exit code.
pub(crate) fn stream(
    mut command: Command,
    input: Vec<u8>,
    limit: Duration,
    mut on: impl FnMut(&[u8]),
) -> Result<Option<i32>, ProcError> {
    let started = Instant::now();
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| ProcError::Start(e.to_string()))?;
    if let Some(mut stdin) = child.stdin.take() {
        thread::spawn(move || {
            let _ = stdin.write_all(&input);
        });
    }
    let (tx, rx) = mpsc::sync_channel::<Vec<u8>>(4);
    if let Some(mut out) = child.stdout.take() {
        thread::spawn(move || {
            let mut piece = vec![0_u8; 64 * 1024];
            while let Ok(n) = out.read(&mut piece) {
                if n == 0 || tx.send(piece[..n].to_vec()).is_err() {
                    break;
                }
            }
        });
    }
    let stopped = |child: &mut std::process::Child| {
        let _ = child.kill();
        let _ = child.wait();
        Err(ProcError::TimedOut)
    };
    loop {
        match rx.recv_timeout(limit.saturating_sub(started.elapsed())) {
            Ok(piece) => on(&piece),
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Err(mpsc::RecvTimeoutError::Timeout) => return stopped(&mut child),
        }
    }
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Ok(status.code()),
            Ok(None) if started.elapsed() < limit => thread::sleep(Duration::from_millis(1)),
            Ok(None) => return stopped(&mut child),
            Err(e) => return Err(ProcError::Start(e.to_string())),
        }
    }
}

pub(crate) fn run(
    mut command: Command,
    input: Vec<u8>,
    limit: Duration,
    cap: usize,
) -> Result<Finished, ProcError> {
    let started = Instant::now();
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| ProcError::Start(e.to_string()))?;
    if let Some(mut stdin) = child.stdin.take() {
        thread::spawn(move || {
            // A child that does not read its input is judged by how it ends.
            let _ = stdin.write_all(&input);
        });
    }
    let out = reader(child.stdout.take(), cap);
    let err = reader(child.stderr.take(), cap);
    let mut pause = Duration::from_millis(1);
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if started.elapsed() < limit => thread::sleep(pause),
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(ProcError::TimedOut);
            }
            Err(e) => return Err(ProcError::Start(e.to_string())),
        }
        pause = (pause * 2).min(Duration::from_millis(20));
    };
    // A grandchild may still hold the pipes open: the same limit covers the reading, and
    // the reader threads are left behind rather than waited for.
    let left = || {
        limit
            .saturating_sub(started.elapsed())
            .max(Duration::from_secs(1))
    };
    let (stdout, over_out) = out.recv_timeout(left()).map_err(|_| ProcError::TimedOut)?;
    let (stderr, over_err) = err.recv_timeout(left()).map_err(|_| ProcError::TimedOut)?;
    if over_out || over_err {
        return Err(ProcError::TooMuch);
    }
    Ok(Finished {
        code: status.code(),
        stdout,
        stderr,
    })
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn sh(script: &str) -> Command {
        let mut c = Command::new("sh");
        c.args(["-c", script]);
        c
    }

    #[test]
    fn a_program_that_hangs_is_stopped_and_one_that_floods_is_refused() {
        let limit = Duration::from_millis(300);
        let started = Instant::now();
        assert_eq!(
            run(sh("sleep 30"), Vec::new(), limit, 10).err(),
            Some(ProcError::TimedOut)
        );
        assert!(started.elapsed() < Duration::from_secs(10));
        // The shell ends but a grandchild keeps the pipe: still within the limit.
        assert_eq!(
            run(sh("sleep 30 & exit 0"), Vec::new(), limit, 10).err(),
            Some(ProcError::TimedOut)
        );
        assert_eq!(
            run(
                sh("head -c 100000 /dev/zero"),
                Vec::new(),
                Duration::from_secs(10),
                10
            )
            .err(),
            Some(ProcError::TooMuch)
        );
        let echoed = run(sh("cat"), b"abc".to_vec(), Duration::from_secs(10), 10).unwrap();
        assert_eq!(
            (echoed.code, echoed.stdout.as_slice()),
            (Some(0), b"abc".as_slice())
        );
    }
}
