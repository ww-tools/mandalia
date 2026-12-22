//! Fetching one file whose size and hash are known before it is asked for.
//!
//! The bytes are written to a temporary file beside the wanted place and hashed as they
//! arrive; the file is given its name only when both size and hash are right. A redirect is
//! never followed, so nothing is taken from anywhere but the address that was asked for.

use crate::client::Client;
use crate::dial::chain;
use crate::error::WireError;
use crate::io::{Either, race};
use crate::types::{Headers, Method, Target};
use http_body_util::BodyExt;
use sha2::{Digest, Sha256};
use std::fs::{self, File, OpenOptions, TryLockError};
use std::future::Future;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;
use tokio::time::{sleep, timeout};

/// How often a waiting fetch looks whether it was cancelled.
const LOOK: Duration = Duration::from_millis(50);

/// The one file asked for.
#[derive(Clone, Copy, Debug)]
pub struct FileWanted<'a> {
    /// `https://host[:port]/path`.
    pub address: &'a str,
    /// Its exact size in bytes; nothing longer is ever written.
    pub size: u64,
    /// Its SHA-256, as 64 hex digits.
    pub sha256: &'a str,
    /// The longest the whole fetch may take.
    pub deadline: Duration,
    /// `host:port` of a test server that may be spoken to without encryption. The product
    /// gives `None`.
    pub test_server: Option<&'a str>,
}

/// Why the file was not fetched. Nothing is left behind after any of these.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FetchError {
    /// The address is not one that may be asked.
    BadAddress(String),
    /// The other computer could not be reached, or the connection was lost.
    NoConnection(String),
    /// The file is not as long as it should be. `got` is what had arrived or was announced.
    WrongSize {
        wanted: u64,
        got: u64,
    },
    /// The file is not the one that was asked for.
    WrongHash,
    /// The other computer pointed somewhere else.
    Redirected,
    /// The other computer answered with this status instead of the file.
    Refused(u16),
    /// The person or the program stopped it.
    Cancelled,
    /// It did not finish in the time allowed.
    TooSlow,
    DiskFull,
    /// The file could not be written for another reason.
    Disk(String),
}

impl std::fmt::Display for FetchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::BadAddress(why) => write!(f, "The address cannot be used: {why}."),
            Self::NoConnection(why) => write!(
                f,
                "There is no connection, so the file could not be downloaded: {why}"
            ),
            Self::WrongSize { wanted, got } => write!(
                f,
                "The downloaded file has the wrong size ({got} bytes instead of {wanted}), \
                 so it was deleted."
            ),
            Self::WrongHash => f.write_str(
                "The downloaded file is not the one that was expected, so it was deleted.",
            ),
            Self::Redirected => {
                f.write_str("The website pointed to another place, so nothing was downloaded.")
            }
            Self::Refused(status) => {
                write!(f, "The website said no (answer {status}).")
            }
            Self::Cancelled => f.write_str("The download was stopped."),
            Self::TooSlow => f.write_str("The download took too long and was stopped."),
            Self::DiskFull => f.write_str("The disk is full. Free some space and try again."),
            Self::Disk(why) => write!(f, "The file could not be saved: {why}"),
        }
    }
}

impl std::error::Error for FetchError {}

fn disk(e: &io::Error) -> FetchError {
    use io::ErrorKind::{QuotaExceeded, StorageFull};
    if matches!(e.kind(), StorageFull | QuotaExceeded) {
        FetchError::DiskFull
    } else {
        FetchError::Disk(e.to_string())
    }
}

fn lost(e: &WireError) -> FetchError {
    if let WireError::Input(why) = e {
        FetchError::BadAddress(why.clone())
    } else {
        FetchError::NoConnection(e.to_string())
    }
}

/// Where to connect and what to ask for.
fn place(wanted: &FileWanted<'_>) -> Result<(Target, String), FetchError> {
    let bad = |why: &str| FetchError::BadAddress(why.to_string());
    let (secure, rest) = match wanted.address.split_once("://") {
        Some(("https", rest)) => (true, rest),
        Some(("http", rest)) => (false, rest),
        _ => return Err(bad("it does not start with https://")),
    };
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (authority, path) = rest.split_at(end);
    if authority.contains('@') {
        return Err(bad("it holds a name or password"));
    }
    if !secure && wanted.test_server != Some(authority) {
        return Err(bad("only encrypted (https) addresses are used"));
    }
    let (host, port) = match authority.rsplit_once(':') {
        Some((host, port)) if !port.contains(']') => {
            let port = port.parse().map_err(|_| bad("its port is not a number"))?;
            (host, port)
        }
        _ => (authority, if secure { 443 } else { 80 }),
    };
    let host = host.trim_start_matches('[').trim_end_matches(']');
    if host.is_empty() {
        return Err(bad("it names no computer"));
    }
    let target = if secure {
        Target::https(host, port)
    } else {
        Target::http(host, port)
    };
    Ok((target, path.to_string()))
}

/// The temporary file: removed when dropped unless it was moved into place.
struct Part {
    path: PathBuf,
    file: File,
    keep: bool,
}

impl Drop for Part {
    fn drop(&mut self) {
        if !self.keep {
            let _ = fs::remove_file(&self.path);
        }
    }
}

/// Whether `found` is a temporary file of the file called `name`.
fn is_part_of(found: &str, name: &str) -> bool {
    let number = |n: &str| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit());
    found
        .strip_prefix(name)
        .and_then(|rest| rest.strip_prefix('.')?.strip_suffix(".part"))
        .and_then(|middle| middle.split_once('-'))
        .is_some_and(|(process, n)| number(process) && number(n))
}

/// Whether a running fetch holds this temporary file: it keeps a lock on its own, which the
/// system drops when the fetch or its program ends.
fn in_use(part: &Path) -> bool {
    File::open(part).is_ok_and(|f| matches!(f.try_lock(), Err(TryLockError::WouldBlock)))
}

/// Removes what an interrupted fetch of this file left, and opens a new temporary file.
fn new_part(to: &Path) -> Result<Part, FetchError> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let (Some(folder), Some(name)) = (to.parent(), to.file_name()) else {
        return Err(FetchError::Disk("there is no file name".to_string()));
    };
    let name = name.to_string_lossy();
    for entry in fs::read_dir(folder).map_err(|e| disk(&e))?.flatten() {
        let found = entry.file_name().to_string_lossy().into_owned();
        if is_part_of(&found, &name) && !in_use(&entry.path()) {
            let _ = fs::remove_file(entry.path());
        }
    }
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let path = folder.join(format!("{name}.{}-{n}.part", std::process::id()));
    let file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .map_err(|e| disk(&e))?;
    // Where files cannot be locked, only a second fetch at the same moment loses by it.
    let _ = file.try_lock();
    Ok(Part {
        path,
        file,
        keep: false,
    })
}

/// Counts, hashes and writes what arrives.
struct Arrived {
    hash: Sha256,
    bytes: u64,
    wanted: u64,
}

impl Arrived {
    fn take(&mut self, data: &[u8], out: &mut impl Write) -> Result<(), FetchError> {
        self.bytes = self.bytes.saturating_add(data.len() as u64);
        if self.bytes > self.wanted {
            return Err(FetchError::WrongSize {
                wanted: self.wanted,
                got: self.bytes,
            });
        }
        out.write_all(data).map_err(|e| disk(&e))?;
        self.hash.update(data);
        Ok(())
    }

    fn check(self, sha256: &str) -> Result<(), FetchError> {
        if self.bytes != self.wanted {
            return Err(FetchError::WrongSize {
                wanted: self.wanted,
                got: self.bytes,
            });
        }
        let found: String = self
            .hash
            .finalize()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        if found.eq_ignore_ascii_case(sha256) {
            Ok(())
        } else {
            Err(FetchError::WrongHash)
        }
    }
}

/// `work`, given up as soon as `cancel` is set.
async fn unless_cancelled<T>(
    cancel: &AtomicBool,
    work: impl Future<Output = T>,
) -> Result<T, FetchError> {
    let watch = async {
        while !cancel.load(Ordering::Acquire) {
            sleep(LOOK).await;
        }
    };
    match race(watch, work).await {
        Either::First(()) => Err(FetchError::Cancelled),
        Either::Second(done) => Ok(done),
    }
}

impl Client {
    /// Fetches the wanted file to `to`, whose folder must exist. `progress` is told how many
    /// bytes have arrived; setting `cancel` stops it. The file appears at `to` only whole and
    /// checked; on any failure nothing is left behind and a file already at `to` is untouched.
    /// The client's `connect` limit and, as the longest silence, `stream_idle` apply too.
    pub fn fetch_file(
        &self,
        wanted: &FileWanted<'_>,
        to: &Path,
        progress: &mut dyn FnMut(u64),
        cancel: &AtomicBool,
    ) -> Result<(), FetchError> {
        let (target, path) = place(wanted)?;
        let mut part = new_part(to)?;
        let mut arrived = Arrived {
            hash: Sha256::new(),
            bytes: 0,
            wanted: wanted.size,
        };
        let inner = &self.inner;
        let whole = async {
            let none = Headers::new();
            let ask = inner
                .dialer
                .dispatch(&target, &Method::Get, &path, &none, Vec::new());
            let answer = unless_cancelled(cancel, timeout(inner.limits.total, ask))
                .await?
                .map_err(|_| FetchError::TooSlow)?
                .map_err(|e| lost(&e))?;
            let status = answer.status().as_u16();
            if (300..400).contains(&status) {
                return Err(FetchError::Redirected);
            }
            if status != 200 {
                return Err(FetchError::Refused(status));
            }
            let announced = answer
                .headers()
                .get(hyper::header::CONTENT_LENGTH)
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.parse::<u64>().ok());
            if let Some(got) = announced.filter(|got| *got != wanted.size) {
                return Err(FetchError::WrongSize {
                    wanted: wanted.size,
                    got,
                });
            }
            let mut body = answer.into_body();
            loop {
                let next = timeout(inner.limits.stream_idle, body.frame());
                let frame = unless_cancelled(cancel, next)
                    .await?
                    .map_err(|_| FetchError::TooSlow)?;
                let Some(frame) = frame else {
                    return Ok(());
                };
                let frame = frame.map_err(|e| FetchError::NoConnection(chain(&e)))?;
                if let Ok(data) = frame.into_data() {
                    arrived.take(&data, &mut part.file)?;
                    progress(arrived.bytes);
                }
            }
        };
        inner.rt.block_on(async {
            timeout(wanted.deadline, whole)
                .await
                .map_err(|_| FetchError::TooSlow)?
        })?;
        arrived.check(wanted.sha256)?;
        part.file.sync_all().map_err(|e| disk(&e))?;
        fs::rename(&part.path, to).map_err(|e| disk(&e))?;
        part.keep = true;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::*;
    use crate::types::ClientLimits;
    use std::net::TcpListener;
    use std::time::Instant;

    const WAIT: Duration = Duration::from_secs(5);
    const BODY: &[u8] = b"the program, as released";
    /// SHA-256 of `BODY`, worked out by the test itself.
    fn sum(data: &[u8]) -> String {
        Sha256::digest(data)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect()
    }

    struct Folder(PathBuf);

    impl Folder {
        fn new() -> Folder {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let n = NEXT.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!("wire-fetch-{}-{n}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).unwrap();
            Folder(path)
        }

        fn names(&self) -> Vec<String> {
            let mut names: Vec<_> = fs::read_dir(&self.0)
                .unwrap()
                .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                .collect();
            names.sort();
            names
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// Answers one request with each part after its pause, then closes.
    fn server(parts: Vec<(u64, Vec<u8>)>) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap().to_string();
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let _ = read_head(&mut stream, WAIT);
            for (pause, bytes) in parts {
                std::thread::sleep(Duration::from_millis(pause));
                if stream.write_all(&bytes).is_err() {
                    break;
                }
            }
        });
        address
    }

    fn head(length: usize) -> Vec<u8> {
        format!("HTTP/1.1 200 OK\r\ncontent-length: {length}\r\n\r\n").into_bytes()
    }

    fn patient() -> Client {
        Client::new(ClientLimits::default()).unwrap()
    }

    struct Asked {
        folder: Folder,
        got: Result<(), FetchError>,
        progress: Vec<u64>,
    }

    fn ask_with(authority: &str, deadline: Duration, cancel: &AtomicBool) -> Asked {
        let folder = Folder::new();
        let address = format!("http://{authority}/releases/program");
        let sha256 = sum(BODY);
        let wanted = FileWanted {
            address: &address,
            size: BODY.len() as u64,
            sha256: &sha256,
            deadline,
            test_server: Some(authority),
        };
        let mut progress = Vec::new();
        let got = patient().fetch_file(
            &wanted,
            &folder.0.join("program"),
            &mut |n| progress.push(n),
            cancel,
        );
        Asked {
            folder,
            got,
            progress,
        }
    }

    fn ask(parts: Vec<(u64, Vec<u8>)>) -> Asked {
        ask_with(&server(parts), WAIT, &AtomicBool::new(false))
    }

    fn failed(asked: &Asked) -> &FetchError {
        assert_eq!(asked.folder.names(), Vec::<String>::new());
        asked.got.as_ref().unwrap_err()
    }

    #[test]
    fn the_right_file_is_put_in_place_with_its_progress() {
        let asked = ask(vec![
            (0, head(BODY.len())),
            (0, BODY[..5].to_vec()),
            (30, BODY[5..].to_vec()),
        ]);
        assert_eq!(asked.got, Ok(()));
        assert_eq!(asked.folder.names(), ["program"]);
        assert_eq!(fs::read(asked.folder.0.join("program")).unwrap(), BODY);
        assert_eq!(asked.progress.last(), Some(&(BODY.len() as u64)));
        assert!(asked.progress.windows(2).all(|w| w[0] < w[1]));
    }

    #[test]
    fn a_wrong_file_of_the_right_length_is_deleted() {
        let asked = ask(vec![(0, head(BODY.len())), (0, vec![b'x'; BODY.len()])]);
        assert_eq!(failed(&asked), &FetchError::WrongHash);
    }

    #[test]
    fn a_file_that_is_too_long_or_too_short_has_the_wrong_size() {
        let longer = [BODY, b"more"].concat();
        let unannounced = b"HTTP/1.1 200 OK\r\nconnection: close\r\n\r\n".to_vec();
        for parts in [
            vec![(0, head(longer.len())), (0, longer.clone())],
            vec![(0, unannounced.clone()), (0, longer.clone())],
            vec![(0, unannounced), (0, BODY[..3].to_vec())],
        ] {
            let asked = ask(parts);
            assert!(matches!(failed(&asked), FetchError::WrongSize { .. }));
        }
    }

    #[test]
    fn a_file_that_grows_too_long_is_given_up_at_once_and_not_written() {
        let head = b"HTTP/1.1 200 OK\r\nconnection: close\r\n\r\n".to_vec();
        let longer = [BODY, b"more"].concat();
        // The server stays open, so only the limit itself can end this in time.
        let asked = ask(vec![(0, head), (0, longer), (8000, b"x".to_vec())]);
        assert!(matches!(failed(&asked), FetchError::WrongSize { .. }));
        assert!(asked.progress.iter().all(|n| *n <= BODY.len() as u64));

        let mut arrived = Arrived {
            hash: Sha256::new(),
            bytes: 0,
            wanted: 3,
        };
        let mut out = Vec::new();
        assert!(arrived.take(b"data", &mut out).is_err());
        assert_eq!(out, b"");
    }

    #[test]
    fn a_download_cut_off_leaves_nothing_and_an_unreachable_server_is_no_connection() {
        let asked = ask(vec![(0, head(BODY.len())), (0, BODY[..7].to_vec())]);
        assert!(matches!(failed(&asked), FetchError::NoConnection(_)));
        let port = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .to_string();
        let asked = ask_with(&port, WAIT, &AtomicBool::new(false));
        assert!(matches!(failed(&asked), FetchError::NoConnection(_)));
    }

    #[test]
    fn a_redirect_is_not_followed_and_a_refusal_keeps_its_status() {
        let moved = b"HTTP/1.1 302 Found\r\nlocation: https://elsewhere.test/x\r\ncontent-length: 0\r\n\r\n";
        assert_eq!(
            failed(&ask(vec![(0, moved.to_vec())])),
            &FetchError::Redirected
        );
        let no = b"HTTP/1.1 403 Forbidden\r\ncontent-length: 0\r\n\r\n";
        assert_eq!(
            failed(&ask(vec![(0, no.to_vec())])),
            &FetchError::Refused(403)
        );
    }

    #[test]
    fn a_slow_download_ends_at_its_deadline() {
        let parts = vec![
            (0, head(BODY.len())),
            (0, BODY[..2].to_vec()),
            (3000, BODY[2..].to_vec()),
        ];
        let began = Instant::now();
        let asked = ask_with(
            &server(parts),
            Duration::from_millis(300),
            &AtomicBool::new(false),
        );
        assert_eq!(failed(&asked), &FetchError::TooSlow);
        assert!(began.elapsed() < Duration::from_millis(2500));
    }

    #[test]
    fn a_download_cancelled_in_the_middle_stops_at_once() {
        let cancel = std::sync::Arc::new(AtomicBool::new(false));
        let later = std::sync::Arc::clone(&cancel);
        let parts = vec![
            (0, head(BODY.len())),
            (0, BODY[..2].to_vec()),
            (3000, BODY[2..].to_vec()),
        ];
        let address = server(parts);
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(200));
            later.store(true, Ordering::Release);
        });
        let began = Instant::now();
        let asked = ask_with(&address, WAIT, &cancel);
        assert_eq!(failed(&asked), &FetchError::Cancelled);
        assert_eq!(asked.progress, [2]);
        assert!(began.elapsed() < Duration::from_millis(2500));
    }

    #[test]
    fn an_interrupted_attempts_leftover_is_cleared_and_a_file_in_place_survives_a_failure() {
        let folder = Folder::new();
        let to = folder.0.join("program");
        fs::write(&to, "old").unwrap();
        fs::write(folder.0.join("program.7-0.part"), "half").unwrap();
        fs::write(folder.0.join("other.part"), "not ours").unwrap();
        fs::write(folder.0.join("program.tar.part"), "not ours").unwrap();
        drop(new_part(&to).unwrap());
        assert_eq!(
            folder.names(),
            ["other.part", "program", "program.tar.part"]
        );
        assert_eq!(fs::read(&to).unwrap(), b"old");
    }

    #[test]
    fn https_is_fetched_and_checked_like_any_other() {
        let pki = pki(&["localhost"]);
        let secure = tls_server(&pki);
        let client = Client::with_root(ClientLimits::default(), pki.root_der.clone()).unwrap();
        let folder = Folder::new();
        let address = format!("https://localhost:{}/program", secure.port);
        let sha256 = sum(b"hi").to_uppercase();
        let wanted = FileWanted {
            address: &address,
            size: 2,
            sha256: &sha256,
            deadline: WAIT,
            test_server: None,
        };
        let to = folder.0.join("program");
        let got = client.fetch_file(&wanted, &to, &mut |_| {}, &AtomicBool::new(false));
        assert_eq!(got, Ok(()));
        assert_eq!(fs::read(to).unwrap(), b"hi");
    }

    #[test]
    fn only_https_is_asked_except_of_the_named_test_server() {
        let wanted = |address, test_server| FileWanted {
            address,
            size: 1,
            sha256: "",
            deadline: WAIT,
            test_server,
        };
        for (address, test_server) in [
            ("http://example.test/a", None),
            ("http://example.test/a", Some("127.0.0.1:1")),
            ("http://127.0.0.1:12/a", Some("127.0.0.1:1")),
            ("ftp://example.test/a", None),
            ("example.test/a", None),
            ("https://user@example.test/a", None),
            ("https://:5/a", None),
            ("https://example.test:x/a", None),
        ] {
            let got = place(&wanted(address, test_server));
            assert!(matches!(got, Err(FetchError::BadAddress(_))), "{address}");
        }
        for (address, target, path) in [
            (
                "https://example.test/a/b?c=1",
                Target::https("example.test", 443),
                "/a/b?c=1",
            ),
            ("https://[::1]:8443/a", Target::https("::1", 8443), "/a"),
            ("https://[::1]", Target::https("::1", 443), ""),
        ] {
            assert_eq!(
                place(&wanted(address, None)),
                Ok((target, path.to_string()))
            );
        }
    }

    #[test]
    fn two_fetches_of_one_file_at_once_do_not_spoil_each_other() {
        let folder = Folder::new();
        let to = folder.0.join("program");
        let slow = server(vec![
            (0, head(BODY.len())),
            (0, BODY[..2].to_vec()),
            (600, BODY[2..].to_vec()),
        ]);
        let quick = server(vec![(0, head(BODY.len())), (0, BODY.to_vec())]);
        let fetch = |authority: &str, to: &Path, progress: &mut dyn FnMut(u64)| {
            let address = format!("http://{authority}/program");
            let sha256 = sum(BODY);
            let wanted = FileWanted {
                address: &address,
                size: BODY.len() as u64,
                sha256: &sha256,
                deadline: WAIT,
                test_server: Some(authority),
            };
            patient().fetch_file(&wanted, to, progress, &AtomicBool::new(false))
        };
        let (begun, has_begun) = std::sync::mpsc::channel();
        std::thread::scope(|scope| {
            let first = scope.spawn(|| {
                fetch(&slow, &to, &mut |n| {
                    let _ = begun.send(n);
                })
            });
            has_begun.recv_timeout(WAIT).unwrap();
            assert_eq!(fetch(&quick, &to, &mut |_| {}), Ok(()));
            assert_eq!(first.join().unwrap(), Ok(()));
        });
        assert_eq!(folder.names(), ["program"]);
    }

    #[test]
    fn an_address_that_cannot_be_sent_is_not_called_a_lost_connection() {
        let folder = Folder::new();
        let wanted = FileWanted {
            address: "https://exa mple.test/a",
            size: 1,
            sha256: "",
            deadline: WAIT,
            test_server: None,
        };
        let to = folder.0.join("program");
        let got = patient().fetch_file(&wanted, &to, &mut |_| {}, &AtomicBool::new(false));
        assert!(matches!(got, Err(FetchError::BadAddress(_))), "{got:?}");
        assert_eq!(folder.names(), Vec::<String>::new());
    }

    #[test]
    fn a_silent_server_is_given_up_and_can_be_cancelled_before_it_answers() {
        let limits = ClientLimits {
            stream_idle: Duration::from_millis(200),
            ..ClientLimits::default()
        };
        let silent = server(vec![(0, head(BODY.len())), (3000, BODY.to_vec())]);
        let folder = Folder::new();
        let address = format!("http://{silent}/a");
        let sha256 = sum(BODY);
        let mut wanted = FileWanted {
            address: &address,
            size: BODY.len() as u64,
            sha256: &sha256,
            deadline: WAIT,
            test_server: Some(&silent),
        };
        let to = folder.0.join("program");
        let began = Instant::now();
        let client = Client::new(limits).unwrap();
        let got = client.fetch_file(&wanted, &to, &mut |_| {}, &AtomicBool::new(false));
        assert_eq!(got, Err(FetchError::TooSlow));
        assert!(began.elapsed() < Duration::from_millis(2500));

        let mute = server(vec![(3000, head(BODY.len()))]);
        let address = format!("http://{mute}/a");
        wanted.address = &address;
        wanted.test_server = Some(&mute);
        let cancel = AtomicBool::new(false);
        let began = Instant::now();
        let got = std::thread::scope(|scope| {
            scope.spawn(|| {
                std::thread::sleep(Duration::from_millis(200));
                cancel.store(true, Ordering::Release);
            });
            patient().fetch_file(&wanted, &to, &mut |_| {}, &cancel)
        });
        assert_eq!(got, Err(FetchError::Cancelled));
        assert!(began.elapsed() < Duration::from_millis(2500));
        assert_eq!(folder.names(), Vec::<String>::new());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_full_disk_is_called_a_full_disk() {
        let mut full = OpenOptions::new().write(true).open("/dev/full").unwrap();
        let mut arrived = Arrived {
            hash: Sha256::new(),
            bytes: 0,
            wanted: 4,
        };
        assert_eq!(arrived.take(b"data", &mut full), Err(FetchError::DiskFull));
    }

    #[test]
    fn every_failure_reads_as_a_plain_sentence() {
        for e in [
            FetchError::BadAddress("it names no computer".into()),
            FetchError::NoConnection("x".into()),
            FetchError::WrongSize { wanted: 2, got: 1 },
            FetchError::WrongHash,
            FetchError::Redirected,
            FetchError::Refused(500),
            FetchError::Cancelled,
            FetchError::TooSlow,
            FetchError::DiskFull,
            FetchError::Disk("x".into()),
        ] {
            let text = e.to_string();
            assert!(text.len() > 20 && !text.contains("hash"), "{text}");
        }
    }
}
