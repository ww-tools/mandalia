//! The stand-in as the declared copy of the agent program, and installing it from a server on
//! this computer by the function the product uses.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

/// Serves `body` to every request and counts them.
pub(crate) fn server(body: Vec<u8>) -> (String, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap().to_string();
    let asked = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&asked);
    thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            count.fetch_add(1, Ordering::SeqCst);
            let mut head = Vec::new();
            let mut byte = [0_u8];
            while !head.ends_with(b"\r\n\r\n") && stream.read(&mut byte).unwrap() == 1 {
                head.push(byte[0]);
            }
            let length = body.len();
            let answer = format!("HTTP/1.1 200 OK\r\ncontent-length: {length}\r\n\r\n");
            let _ = stream.write_all(answer.as_bytes());
            let _ = stream.write_all(&body);
        }
    });
    (address, asked)
}

/// The declared program with the stand-in as its copy, served from `address`.
pub(crate) fn row(stand_in: &Path, sha256: &str, address: &str) -> providers::Program {
    let catalogue = providers::Catalogue::load().unwrap();
    let mut row = catalogue
        .adapter("claude-code")
        .and_then(|a| a.program.clone())
        .unwrap();
    let size = std::fs::metadata(stand_in).unwrap().len();
    for platform in &mut row.platforms {
        platform.url = format!("http://{address}/claude");
        platform.size = Some(size);
        platform.sha256 = Some(sha256.to_string());
    }
    row
}
