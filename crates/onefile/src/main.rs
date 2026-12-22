//! One file to double-click. It unpacks the mandalia window, the command
//! line and the web view loader into a new folder under the temporary
//! folder, starts the window from there, and removes the folder when the
//! window closes. The web view keeps its files in that folder too, until
//! setup has installed something. Setup copies the programs to their permanent place.
#![windows_subsystem = "windows"]

use std::path::Path;
use std::process::{Command, ExitCode};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use std::{fs, io};

const WINDOW: &str = "mandalia-app.exe";
const COMMAND_LINE: &str = "mandalia.exe";
const CARRIED: [(&str, &[u8]); 3] = [
    (
        WINDOW,
        include_bytes!(concat!(env!("MANDALIA_PAYLOAD"), "/mandalia-app.exe")),
    ),
    (
        COMMAND_LINE,
        include_bytes!(concat!(env!("MANDALIA_PAYLOAD"), "/mandalia.exe")),
    ),
    (
        "WebView2Loader.dll",
        include_bytes!(concat!(env!("MANDALIA_PAYLOAD"), "/WebView2Loader.dll")),
    ),
];

fn unpack_and_run(dir: &Path) -> io::Result<u8> {
    for (name, bytes) in CARRIED {
        fs::write(dir.join(name), bytes)?;
    }
    let window = Command::new(dir.join(WINDOW))
        .args(std::env::args_os().skip(1))
        .status();
    let status = match window {
        Ok(status) => status,
        // The system would not start the window: Windows refuses some
        // programs that are not signed. The command line says so and runs
        // setup in a browser, so a double-click never does nothing.
        Err(_) => Command::new(dir.join(COMMAND_LINE))
            .arg("setup")
            .args(std::env::args_os().skip(1))
            .status()?,
    };
    Ok(status
        .code()
        .and_then(|code| u8::try_from(code).ok())
        .unwrap_or(1))
}

fn main() -> ExitCode {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_nanos());
    let dir = std::env::temp_dir().join(format!("mandalia-{}-{stamp}", std::process::id()));
    // A new folder, never one that is already there.
    if fs::create_dir(&dir).is_err() {
        return ExitCode::FAILURE;
    }
    let code = unpack_and_run(&dir).unwrap_or(1);
    // The web view's own processes let go of their files a moment after the
    // window closes.
    for _ in 0..20 {
        if fs::remove_dir_all(&dir).is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    ExitCode::from(code)
}
