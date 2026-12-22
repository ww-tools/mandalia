//! The program a runtime needs, installed on this computer (ADR 0013): the one place in the
//! product that fetches a program, and only one a provider file declares, at its exact
//! version, size and checksum. It lies at `<data root>/programs/<name>/<version>/`.

use providers::{CheckedCopy, Program, platform_here};
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::Duration;
use wire::{Client, ClientLimits, FileWanted};

/// The longest a download may take.
const DEADLINE: Duration = Duration::from_secs(30 * 60);
/// The file beside a version's folder that holds the day its checksum was last found right.
const CHECKED: &str = "checked";

/// The copy of this computer's platform and the place it belongs.
fn wanted<'a>(root: &Path, program: &'a Program) -> Result<(CheckedCopy<'a>, PathBuf), String> {
    let copy = program.checked_copy(platform_here())?;
    let file = root
        .join(program.folder())
        .join(Program::file_name(copy.url));
    Ok((copy, file))
}

fn sha256_of(path: &Path) -> io::Result<String> {
    let mut file = File::open(path)?;
    let mut hash = Sha256::new();
    let mut buffer = vec![0_u8; 64 * 1024];
    loop {
        let n = file.read(&mut buffer)?;
        let Some(read) = buffer.get(..n).filter(|r| !r.is_empty()) else {
            break;
        };
        hash.update(read);
    }
    Ok(hash.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// Whether the file holds the declared bytes. An error says nothing about them.
fn right(file: &Path, copy: &CheckedCopy<'_>) -> io::Result<bool> {
    let held = fs::metadata(file)?;
    Ok(held.is_file()
        && held.len() == copy.size
        && sha256_of(file)?.eq_ignore_ascii_case(copy.sha256))
}

/// True when the file of this version is there at its size. The checksum is looked at by
/// [`install`] and [`ready`].
pub fn installed(root: &Path, program: &Program) -> bool {
    wanted(root, program)
        .is_ok_and(|(copy, file)| fs::metadata(file).is_ok_and(|m| m.len() == copy.size))
}

/// True when another version of this program is installed and this one is not: an upgrade
/// of the product brought a new pin.
pub fn outdated(root: &Path, program: &Program) -> bool {
    !installed(root, program) && others(root, program).next().is_some()
}

fn others(root: &Path, program: &Program) -> impl Iterator<Item = PathBuf> {
    let version = program.version.clone();
    let folder = root.join(program.folder());
    let parent = folder.parent().map(Path::to_path_buf);
    parent
        .and_then(|p| fs::read_dir(p).ok())
        .into_iter()
        .flatten()
        .flatten()
        .filter(move |e| e.path().is_dir() && e.file_name().to_string_lossy() != version.as_str())
        .map(|e| e.path())
}

fn stamp(root: &Path, program: &Program) -> PathBuf {
    root.join(format!("{}.{CHECKED}", program.folder()))
}

/// Read and run, never written: the step's user is not the owner.
#[cfg(unix)]
fn seal(file: &Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    for folder in file.ancestors().skip(1).take(3) {
        fs::set_permissions(folder, fs::Permissions::from_mode(0o755))?;
    }
    fs::set_permissions(file, fs::Permissions::from_mode(0o555))
}

/// Windows has no such bits; the folder is mounted into a step read-only.
#[cfg(not(unix))]
fn seal(_file: &Path) -> io::Result<()> {
    Ok(())
}

fn saved(e: &io::Error) -> String {
    format!("The program could not be saved: {e}")
}

/// Installs the declared copy for this computer. A right copy that is already there is
/// kept; anything else at its place is replaced. Other versions go once this one is in.
/// `test_server` is `None` in the product. The words of a failure are for a person.
pub fn install(
    root: &Path,
    program: &Program,
    test_server: Option<&str>,
    progress: &mut dyn FnMut(u64),
    cancel: &AtomicBool,
) -> Result<(), String> {
    let (copy, file) = wanted(root, program)?;
    if !right(&file, &copy).unwrap_or(false) {
        let folder = file.parent().unwrap_or(root);
        fs::create_dir_all(folder).map_err(|e| saved(&e))?;
        // A damaged copy goes first: it must not be used if the download fails.
        if file.is_file() {
            fs::remove_file(&file).map_err(|e| saved(&e))?;
        }
        let client = Client::new(ClientLimits::default()).map_err(|e| e.to_string())?;
        let asked = FileWanted {
            address: copy.url,
            size: copy.size,
            sha256: copy.sha256,
            deadline: DEADLINE,
            test_server,
        };
        client
            .fetch_file(&asked, &file, progress, cancel)
            .map_err(|e| e.to_string())?;
    }
    seal(&file).map_err(|e| saved(&e))?;
    for old in others(root, program) {
        // What cannot be removed now is left; it is never used.
        let mut checked = old.clone().into_os_string();
        checked.push(format!(".{CHECKED}"));
        let _ = fs::remove_file(checked);
        let _ = fs::remove_dir_all(old);
    }
    Ok(())
}

/// Whether the installed program may be used on `day` (days since 1970). Before the first
/// use of a day its checksum is worked out again; a copy that is no longer right is removed.
pub fn ready(root: &Path, program: &Program, day: u64) -> Result<(), String> {
    let (copy, file) = wanted(root, program)?;
    let stamp = stamp(root, program);
    let checked_today = fs::read_to_string(&stamp).is_ok_and(|text| text == day.to_string());
    if checked_today && installed(root, program) {
        return Ok(());
    }
    if !file.is_file() {
        return Err(format!(
            "The program {} {} is not installed yet. Install it on the page for AI accounts.",
            program.name, program.version
        ));
    }
    let unread = |e| {
        format!(
            "The installed copy of {} {} could not be read just now: {e}",
            program.name, program.version
        )
    };
    if !right(&file, &copy).map_err(unread)? {
        let _ = fs::remove_file(&file);
        let _ = fs::remove_file(&stamp);
        return Err(format!(
            "The installed copy of {} {} had changed, so it was removed. Install it again.",
            program.name, program.version
        ));
    }
    // Not kept: it is looked at again at the next use.
    let _ = fs::write(&stamp, day.to_string());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::Temp;
    use providers::Platform;
    use std::io::Write;
    use std::net::TcpListener;

    const BODY: &[u8] = b"#!/bin/sh\necho a stand-in program\n";

    /// Serves `body` to every request, for as long as the test runs.
    fn server(body: &'static [u8]) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap().to_string();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut head = Vec::new();
                let mut byte = [0_u8];
                while !head.ends_with(b"\r\n\r\n") && stream.read(&mut byte).unwrap() == 1 {
                    head.push(byte[0]);
                }
                let length = body.len();
                let answer = format!("HTTP/1.1 200 OK\r\ncontent-length: {length}\r\n\r\n");
                let _ = stream.write_all(answer.as_bytes());
                let _ = stream.write_all(body);
            }
        });
        address
    }

    fn row(server: &str, version: &str) -> Program {
        let sum = Sha256::digest(BODY)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        Program {
            name: "stand-in".to_string(),
            version: version.to_string(),
            terms_link: "https://example.invalid/terms".to_string(),
            checked: "2026-12-22".to_string(),
            platforms: vec![Platform {
                id: platform_here().to_string(),
                url: format!("http://{server}/releases/{version}/program"),
                size: Some(BODY.len() as u64),
                sha256: Some(sum),
            }],
        }
    }

    fn put(root: &Path, program: &Program, server: &str) -> Result<(), String> {
        let cancel = AtomicBool::new(false);
        install(root, program, Some(server), &mut |_| {}, &cancel)
    }

    #[test]
    fn two_installations_of_one_release_hold_the_same_bytes() {
        let server = server(BODY);
        let program = row(&server, "1.0.0");
        let held: Vec<Vec<u8>> = [Temp::new(), Temp::new()]
            .iter()
            .map(|temp| {
                put(temp.path(), &program, &server).unwrap();
                assert!(installed(temp.path(), &program));
                fs::read(temp.path().join("programs/stand-in/1.0.0/program")).unwrap()
            })
            .collect();
        assert_eq!(held, [BODY.to_vec(), BODY.to_vec()]);
    }

    #[test]
    fn a_right_copy_is_kept_without_asking_and_a_wrong_one_is_replaced() {
        let server = server(BODY);
        let program = row(&server, "1.0.0");
        let temp = Temp::new();
        put(temp.path(), &program, &server).unwrap();
        // No server is allowed now: nothing may be asked.
        let cancel = AtomicBool::new(false);
        install(temp.path(), &program, None, &mut |_| panic_(), &cancel).unwrap();
        let file = temp.path().join("programs/stand-in/1.0.0/program");
        writable(&file);
        fs::write(&file, vec![b'x'; BODY.len()]).unwrap();
        put(temp.path(), &program, &server).unwrap();
        assert_eq!(fs::read(&file).unwrap(), BODY);
    }

    fn panic_() {
        unreachable!("nothing is downloaded");
    }

    fn writable(file: &Path) {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(file, fs::Permissions::from_mode(0o755)).unwrap();
        }
        #[cfg(not(unix))]
        let _ = file;
    }

    #[test]
    fn the_first_use_of_a_day_checks_the_copy_again() {
        let server = server(BODY);
        let program = row(&server, "1.0.0");
        let temp = Temp::new();
        let why = ready(temp.path(), &program, 7).unwrap_err();
        assert!(why.contains("not installed yet"), "{why}");
        put(temp.path(), &program, &server).unwrap();
        ready(temp.path(), &program, 7).unwrap();
        let file = temp.path().join("programs/stand-in/1.0.0/program");
        writable(&file);
        fs::write(&file, vec![b'x'; BODY.len()]).unwrap();
        // The same day it is not read again; the next day it is, and removed.
        ready(temp.path(), &program, 7).unwrap();
        let why = ready(temp.path(), &program, 8).unwrap_err();
        assert!(why.contains("had changed"), "{why}");
        assert!(!file.exists());
    }

    #[test]
    fn a_new_pin_is_noticed_and_takes_the_old_version_away() {
        let server = server(BODY);
        let (old, new) = (row(&server, "1.0.0"), row(&server, "1.1.0"));
        let temp = Temp::new();
        assert!(!outdated(temp.path(), &new));
        put(temp.path(), &old, &server).unwrap();
        ready(temp.path(), &old, 7).unwrap();
        assert!(outdated(temp.path(), &new));
        put(temp.path(), &new, &server).unwrap();
        assert!(installed(temp.path(), &new) && !outdated(temp.path(), &new));
        assert!(!temp.path().join("programs/stand-in/1.0.0").exists());
        assert!(!temp.path().join("programs/stand-in/1.0.0.checked").exists());
    }

    #[test]
    fn a_row_without_a_checksum_asks_for_nothing_and_says_so() {
        let mut program = row("127.0.0.1:1", "1.0.0");
        program.platforms[0].sha256 = None;
        let temp = Temp::new();
        let why = put(temp.path(), &program, "127.0.0.1:1").unwrap_err();
        assert!(why.contains("does not name a checked copy"), "{why}");
        assert!(!temp.path().join("programs").exists());
    }

    /// Answers every request with exactly these bytes.
    fn says(answer: Vec<u8>) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap().to_string();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut head = [0_u8; 1024];
                let _ = stream.read(&mut head);
                let _ = stream.write_all(&answer);
            }
        });
        address
    }

    #[test]
    fn a_download_swapped_cut_too_long_or_redirected_is_refused_and_nothing_is_kept() {
        let ok = |length: usize, body: &[u8]| {
            let head = format!("HTTP/1.1 200 OK\r\ncontent-length: {length}\r\n\r\n");
            [head.as_bytes(), body].concat()
        };
        let length = BODY.len();
        let moved =
            b"HTTP/1.1 302 Found\r\nlocation: http://127.0.0.1:1/x\r\ncontent-length: 0\r\n\r\n";
        for (answer, words) in [
            (
                ok(length, &vec![b'x'; length]),
                "not the one that was expected",
            ),
            (ok(length, &BODY[..5]), "no connection"),
            (ok(length + 1, &[BODY, b"x"].concat()), "wrong size"),
            (moved.to_vec(), "pointed to another place"),
        ] {
            let server = says(answer);
            let temp = Temp::new();
            let why = put(temp.path(), &row(&server, "1.0.0"), &server).unwrap_err();
            assert!(why.contains(words), "{words}: {why}");
            let kept = fs::read_dir(temp.path().join("programs/stand-in/1.0.0")).unwrap();
            assert_eq!(kept.count(), 0, "{words}");
        }
    }

    #[test]
    fn the_host_installs_only_the_version_this_release_declares() {
        use crate::host::{LocalHost, Programs};
        use crate::workspace::Workspaces;
        use engine::Host as _;
        let server = server(BODY);
        let temp = Temp::new();
        let program = row(&server, "1.0.0");
        let repos = Workspaces::new(crate::testutil::imported(&temp));
        let host = LocalHost::new(repos).with_programs(Programs {
            data_root: temp.path().to_path_buf(),
            rows: vec![program.clone()],
            test_server: Some(server),
        });
        let cancel = AtomicBool::new(false);
        let other = host.install_program("stand-in", "0.9.0", &mut |_| {}, &cancel);
        assert!(other.is_err());
        assert!(!temp.path().join("programs").exists());
        host.install_program("stand-in", "1.0.0", &mut |_| {}, &cancel)
            .unwrap();
        assert!(installed(temp.path(), &program));
    }

    /// A read that fails says nothing about the bytes: the copy stays.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_copy_that_cannot_be_read_just_now_is_not_thrown_away() {
        let mut program = row("127.0.0.1:1", "1.0.0");
        program.platforms[0].size = Some(0);
        let temp = Temp::new();
        let folder = temp.path().join("programs/stand-in/1.0.0");
        fs::create_dir_all(&folder).unwrap();
        // Its length is 0 and reading it from the start fails.
        std::os::unix::fs::symlink("/proc/self/mem", folder.join("program")).unwrap();
        let why = ready(temp.path(), &program, 7).unwrap_err();
        assert!(why.contains("could not be read"), "{why}");
        assert!(folder.join("program").is_symlink());
    }
}
