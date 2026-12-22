//! The two places setup writes in the Windows registry: the user's PATH and
//! the one-time resume-at-login entry. Both are recorded in the install manifest.
#![allow(unsafe_code)]

use crate::host::PathKind;
use crate::real::string_to_utf16le;
use std::io;
use winreg::enums::{HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, RegType};
use winreg::{RegKey, RegValue};

const ENVIRONMENT: &str = "Environment";
const RUN_ONCE: &str = r"Software\Microsoft\Windows\CurrentVersion\RunOnce";

pub(crate) fn user_path_read() -> io::Result<(String, PathKind)> {
    let key = RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags(ENVIRONMENT, KEY_READ)?;
    match key.get_raw_value("Path") {
        Ok(value) => {
            let kind = if matches!(value.vtype, RegType::REG_SZ) {
                PathKind::Plain
            } else if matches!(value.vtype, RegType::REG_EXPAND_SZ) {
                PathKind::Expandable
            } else {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "your PATH is stored in a form setup does not understand, so it was not changed",
                ));
            };
            // Strict: a PATH that is not clean text is refused, never repaired.
            let (pairs, rest) = value.bytes.as_chunks::<2>();
            let units: Vec<u16> = pairs.iter().map(|pair| u16::from_le_bytes(*pair)).collect();
            match String::from_utf16(&units) {
                Ok(text) if rest.is_empty() => Ok((text.trim_end_matches('\0').to_string(), kind)),
                Ok(_) | Err(_) => Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "your PATH holds text setup cannot read exactly, so it was not changed",
                )),
            }
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok((String::new(), PathKind::Expandable)),
        Err(e) => Err(e),
    }
}

pub(crate) fn user_path_write(value: &str, kind: PathKind) -> io::Result<()> {
    let (key, _) = RegKey::predef(HKEY_CURRENT_USER).create_subkey(ENVIRONMENT)?;
    let vtype = match kind {
        PathKind::Plain => RegType::REG_SZ,
        PathKind::Expandable => RegType::REG_EXPAND_SZ,
    };
    key.set_raw_value(
        "Path",
        &RegValue {
            bytes: string_to_utf16le(value),
            vtype,
        },
    )?;
    announce_environment_change();
    Ok(())
}

pub(crate) fn run_once_set(name: &str, command: &str) -> io::Result<()> {
    let (key, _) = RegKey::predef(HKEY_CURRENT_USER).create_subkey(RUN_ONCE)?;
    key.set_value(name, &command.to_string())
}

/// True while the entry is there. Windows takes it out when it runs it at
/// the next sign-in.
pub(crate) fn run_once_waiting(name: &str) -> bool {
    RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey_with_flags(RUN_ONCE, KEY_READ)
        .and_then(|key| key.get_raw_value(name))
        .is_ok()
}

pub(crate) fn run_once_clear(name: &str) -> io::Result<()> {
    let key = match RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags(RUN_ONCE, KEY_WRITE) {
        Ok(key) => key,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    match key.delete_value(name) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        Ok(()) | Err(_) => Ok(()),
    }
}

#[link(name = "user32")]
unsafe extern "system" {
    fn SendMessageTimeoutW(
        hwnd: isize,
        msg: u32,
        wparam: usize,
        lparam: *const u16,
        flags: u32,
        timeout: u32,
        result: *mut usize,
    ) -> isize;
}

/// Tells running programs that the environment changed, so a terminal opened
/// after setup sees the new PATH without signing out.
fn announce_environment_change() {
    const HWND_BROADCAST: isize = 0xffff;
    const WM_SETTINGCHANGE: u32 = 0x001A;
    const SMTO_ABORTIFHUNG: u32 = 0x0002;
    let text: Vec<u16> = "Environment"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let mut result: usize = 0;
    // SAFETY: `text` is a NUL-terminated UTF-16 string that outlives the call,
    // and `result` is a valid place for the reply. WM_SETTINGCHANGE reads the
    // last argument as a string and nothing else.
    unsafe {
        SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            0,
            text.as_ptr(),
            SMTO_ABORTIFHUNG,
            5000,
            &mut result,
        );
    }
}
