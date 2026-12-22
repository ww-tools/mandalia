//! `relay` as a program of its own: it says where it listens, passes a listed name, refuses
//! another and, told to stop, says what it did.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

fn ask(at: &str, target: &str) -> (TcpStream, String) {
    let mut stream = TcpStream::connect(at).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    write!(stream, "CONNECT {target} HTTP/1.1\r\n\r\n").unwrap();
    let mut head = Vec::new();
    let mut byte = [0u8];
    while !head.ends_with(b"\r\n\r\n") && stream.read(&mut byte).unwrap() == 1 {
        head.push(byte[0]);
    }
    (stream, String::from_utf8_lossy(&head).into_owned())
}

/// Ends the program when the test ends, however it ends.
struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn the_list_of_commands_a_person_reads_leaves_the_relay_out() {
    let said = Command::new(env!("CARGO_BIN_EXE_mandalia"))
        .arg("help")
        .output()
        .unwrap();
    let said = String::from_utf8(said.stdout).unwrap();
    assert!(said.contains("status"), "{said}");
    assert!(!said.contains("relay"), "{said}");
}

#[test]
fn the_relay_runs_from_its_arguments() {
    let far = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = far.local_addr().unwrap().port();
    std::thread::spawn(move || {
        let (mut stream, _) = far.accept().unwrap();
        stream.write_all(b"hello").unwrap();
    });
    let listed = format!("localhost:{port}");
    let child = Command::new(env!("CARGO_BIN_EXE_mandalia"))
        .args(["relay", "--listen", "127.0.0.1:0", "--allow", &listed])
        .args(["--from", "127.0.0.0/8"])
        .arg("--allow-private")
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut running = Running(child);
    let child = &mut running.0;
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let first = lines.next().unwrap().unwrap();
    let at = first.strip_prefix("relay: listening on ").unwrap();

    let (mut stream, head) = ask(at, &listed);
    assert!(head.starts_with("HTTP/1.1 200 "), "{head}");
    stream.shutdown(Shutdown::Write).unwrap();
    let mut got = String::new();
    stream.read_to_string(&mut got).unwrap();
    assert_eq!(got, "hello");
    let (_, head) = ask(at, "other.test:443");
    assert!(head.starts_with("HTTP/1.1 403 "), "{head}");

    #[cfg(unix)]
    {
        let kill = format!("kill -TERM {}", child.id());
        let sent = Command::new("sh").args(["-c", &kill]).status().unwrap();
        assert!(sent.success());
        assert_eq!(child.wait().unwrap().code(), Some(0));
        let said: Vec<String> = lines.map(Result::unwrap).collect();
        let last = said.last().unwrap();
        assert!(last.starts_with("relay: 1 opened, 1 refused"), "{said:?}");
    }
}
