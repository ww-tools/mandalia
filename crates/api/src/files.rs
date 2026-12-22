//! The interface's files, served from a folder given at start (ADR 0007). Nothing outside the
//! folder can be named, a folder is never listed, and a path that is no file gives the page.

use std::path::{Path, PathBuf};

const MAX_FILE: u64 = 32 * 1024 * 1024;

pub(crate) fn content_type(path: &Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()).unwrap_or("") {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" | "map" => "application/json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        "woff" => "font/woff",
        "txt" | "md" => "text/plain; charset=utf-8",
        "wasm" => "application/wasm",
        _ => "application/octet-stream",
    }
}

/// `%41` to `A`; `None` for a broken escape or a result that is not text.
pub(crate) fn percent_decode(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] == b'%' {
            let hex = bytes.get(at + 1..at + 3)?;
            if !hex.iter().all(u8::is_ascii_hexdigit) {
                return None;
            }
            out.push(u8::from_str_radix(std::str::from_utf8(hex).ok()?, 16).ok()?);
            at += 3;
        } else {
            out.push(bytes[at]);
            at += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// The file a request path names inside `root`, or `None` when it names none.
fn named(root: &Path, path: &str) -> Option<PathBuf> {
    let decoded = percent_decode(path)?;
    let mut file = root.to_path_buf();
    for part in decoded.split('/').filter(|p| !p.is_empty()) {
        if part.starts_with('.') || part.contains(['\\', ':', '\0']) {
            return None;
        }
        file.push(part);
    }
    // A link that leads out of the folder names nothing.
    let real = file.canonicalize().ok()?;
    let inside = root.canonicalize().ok()?;
    (real.starts_with(inside) && real.is_file()).then_some(real)
}

/// The bytes and type for a path: the named file, else `index.html`.
pub fn serve(root: &Path, path: &str) -> Option<(&'static str, Vec<u8>)> {
    let file = named(root, path).or_else(|| named(root, "/index.html"))?;
    if std::fs::metadata(&file).ok()?.len() > MAX_FILE {
        return None;
    }
    Some((content_type(&file), std::fs::read(&file).ok()?))
}
