//! What someone on the same computer could try, and what a careless moment could leave behind.

use crate::support::Kit;
use std::net::TcpListener;
use wire::Outgoing;

/// A kernel that ended without tidying up leaves its address behind. Whoever listens there
/// next must not be handed the key.
#[test]
fn the_sign_in_key_is_not_sent_to_an_address_left_behind() {
    let kit = Kit::set_up();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    std::fs::create_dir_all(kit.data.join("secrets")).unwrap();
    std::fs::write(kit.data.join("secrets/admin-token"), "canary-admin-key").unwrap();
    let address = listener.local_addr().unwrap().to_string();
    std::fs::write(kit.data.join("kernel.address"), address).unwrap();
    // A command that did connect would wait for an answer that never comes.
    let ran = kit.run(&["status"]);
    assert!(listener.accept().is_err(), "something connected");
    assert_eq!(ran.code, 2, "{}", ran.err);
    assert!(ran.err.contains("is not running"), "{}", ran.err);
    assert_eq!(kit.run(&["stop"]).code, 1);
    assert!(listener.accept().is_err(), "something connected");
}

#[test]
fn an_empty_key_file_is_made_again_and_a_new_key_ends_the_old_one() {
    let mut kit = Kit::serving();
    let first = kit.token();
    let file = kit.data.join("secrets/admin-token");
    for left in [Some(""), None] {
        kit.run(&["stop"]).ok();
        assert_eq!(kit.wait_end(), 0);
        match left {
            Some(text) => std::fs::write(&file, text).unwrap(),
            None => std::fs::remove_file(&file).unwrap(),
        }
        kit.serve(&[]);
        kit.run(&["status"]).ok();
    }
    let (status, _) = kit.request(kit.port, Outgoing::get("/api/v1/status"), Some(&first));
    assert_eq!(status, 401);
}

#[cfg(unix)]
#[test]
fn a_variable_that_is_not_text_does_not_stop_the_program() {
    use std::os::unix::ffi::OsStrExt;
    let odd = std::ffi::OsStr::from_bytes(b"\xff\xfe");
    let mut kit = Kit::set_up();
    for args in [["config", "check"], ["config", "show"]] {
        let ran = crate::support::finish(kit.command(&args).env("ODD", odd), "");
        assert_eq!(ran.code, 0, "{args:?} {}", ran.err);
    }
    let mut command = kit.command(&["serve"]);
    command.env("ODD", odd);
    kit.spawn(command);
    kit.wait_ready();
    kit.run(&["stop"]).ok();
    assert_eq!(kit.wait_end(), 0);
}

#[cfg(unix)]
#[test]
fn the_data_folder_and_the_logs_are_for_their_owner_only() {
    use std::os::unix::fs::PermissionsExt;
    let kit = Kit::serving();
    for folder in [kit.data.clone(), kit.data.join("logs")] {
        let mode = std::fs::metadata(&folder).unwrap().permissions().mode();
        assert_eq!(mode & 0o077, 0, "{} {mode:o}", folder.display());
    }
}
