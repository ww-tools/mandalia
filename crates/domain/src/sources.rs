//! The outside sites a product may reach. A name covers the names below it.
use crate::ProductKind;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// What every step that runs Claude is given.
pub const CLAUDE_ENV: &[(&str, &str)] = &[
    ("CLAUDE_CONFIG_DIR", "/claude"),
    ("DISABLE_AUTOUPDATER", "1"),
    ("DISABLE_UPDATES", "1"),
    ("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1"),
    ("CLAUDE_CODE_DISABLE_AUTO_MEMORY", "1"),
    // It would otherwise stop helpers 10 minutes after the worker's last words, throw their work
    // away and call that success. The step's own limits end one that hangs.
    ("CLAUDE_CODE_PRINT_BG_WAIT_CEILING_MS", "0"),
    ("ENABLE_CLAUDEAI_MCP_SERVERS", "false"),
    // A key would silently take the place of the person's sign-in.
    ("ANTHROPIC_API_KEY", ""),
    ("ANTHROPIC_AUTH_TOKEN", ""),
    ("CLAUDE_CODE_OAUTH_TOKEN", ""),
];

/// Names that mandalia, the system or the program that starts containers reads. A key is set for
/// that program too, so one of these would change what it does.
const TAKEN: &[&str] = &[
    "PORT",
    "HOME",
    "DATA_DIR",
    "APP_URL",
    "GRAPHICS_CARD",
    "PATH",
    "NODE_OPTIONS",
    "NODE_USE_ENV_PROXY",
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "NO_PROXY",
    "ALL_PROXY",
    "FTP_PROXY",
    "NVIDIA_DRIVER_CAPABILITIES",
    "NVIDIA_VISIBLE_DEVICES",
];
const TAKEN_STARTS: &[&str] = &["ANTHROPIC_", "CLAUDE_", "LD_", "DOCKER_", "MANDALIA_"];

/// A key that a source asks for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct SourceKey {
    /// The environment variable the product reads it from.
    pub name: String,
    /// One plain sentence on where the person gets it and whether it costs anything.
    pub from: String,
}

/// A key of a product as its page shows it. Never the key itself.
#[derive(Clone, Debug, Serialize, TS)]
#[ts(export)]
pub struct KeyState {
    pub name: String,
    pub from: String,
    pub saved: bool,
}

/// The one check of a source's key, wherever it comes from.
pub fn check_key(key: &SourceKey, kind: ProductKind) -> Result<(), String> {
    let name = &key.name;
    let shown: String = name.chars().take(80).collect();
    if kind != ProductKind::App {
        return Err("A website or Claude artifact cannot keep a key secret, as anyone who opens it could read it. Use a source without a key, or make it an app.".into());
    }
    let written = name.len() <= 64 && name.starts_with(|c: char| c.is_ascii_uppercase()) && name.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_');
    if !written {
        return Err(format!("\"{shown}\" cannot be a key's name. Use capital letters, digits and _, starting with a letter, at most 64."));
    }
    if TAKEN.contains(&name.as_str()) || TAKEN_STARTS.iter().any(|s| name.starts_with(s)) || CLAUDE_ENV.iter().any(|(n, _)| n == name) {
        return Err(format!("\"{shown}\" cannot be a key's name, as it is already used."));
    }
    if key.from.trim().is_empty() || key.from.chars().count() > crate::results::PLAIN {
        return Err(format!("Say in one sentence where the person gets {shown} and whether it costs anything."));
    }
    Ok(())
}

/// Endings that never name a site on the public internet.
const RESERVED: &[&str] = &["local", "localhost", "localdomain", "internal", "intranet", "lan", "home", "corp", "private", "arpa", "test", "invalid", "example", "onion", "alt"];

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct Source {
    pub host: String,
    /// One plain sentence on what it is for.
    pub purpose: String,
    /// Only for a source that asks for a key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub key: Option<SourceKey>,
}

/// The one check of a site's name, wherever it comes from.
pub fn check_host(host: &str) -> Result<(), String> {
    let label = |l: &str| (1..=63).contains(&l.len()) && !l.starts_with('-') && !l.ends_with('-') && l.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
    let labels: Vec<&str> = host.split('.').collect();
    let last = labels.last().copied().unwrap_or("");
    // An ending that starts with a letter is never part of an address in numbers, however written.
    let named = last.len() >= 2 && last.starts_with(|c: char| c.is_ascii_lowercase());
    if host.len() <= 253 && labels.len() >= 2 && labels.iter().all(|l| label(l)) && named && !RESERVED.contains(&last) {
        return Ok(());
    }
    let shown: String = host.chars().take(80).collect();
    Err(format!("\"{shown}\" is not a site's name. Write only the name, in small letters, such as example.com: no https://, no slash, no port and no address in numbers."))
}

/// Whether the source `name` lets `host` be reached: itself and the names below it.
pub fn covers(name: &str, host: &str) -> bool {
    host.strip_suffix(name).is_some_and(|below| below.is_empty() || below.ends_with('.'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_cannot_take_a_name_that_is_already_used() {
        let check = |name: &str| check_key(&SourceKey { name: name.into(), from: "Free at example.com.".into() }, ProductKind::App);
        for good in ["OPENWEATHER_API_KEY", "A", "KEY2", "NVIDIA_API_KEY", "PORTAL_KEY"] {
            assert!(check(good).is_ok(), "{good}");
        }
        for (name, _) in CLAUDE_ENV {
            assert!(check(name).is_err(), "{name}");
        }
        for taken in
            ["ANTHROPIC_BASE_URL", "CLAUDE_X", "PORT", "HOME", "DATA_DIR", "APP_URL", "GRAPHICS_CARD", "PATH", "NODE_OPTIONS", "HTTP_PROXY", "HTTPS_PROXY", "NO_PROXY", "LD_PRELOAD", "DOCKER_HOST"]
        {
            assert!(check(taken).unwrap_err().contains("already used"), "{taken}");
        }
        for odd in ["", "lower", "1KEY", "_KEY", "A-B", "A B", "A=B", "A/..", "KEY\n", &"A".repeat(65)] {
            assert!(check(odd).is_err(), "{odd:?}");
        }
    }

    #[test]
    fn only_a_public_host_name_can_be_a_source() {
        for good in ["boundrift.com", "www.boundrift.com", "api.open-meteo.com", "a1.co.uk", "xn--bcher-kva.de", "8.example.org"] {
            assert!(check_host(good).is_ok(), "{good}");
        }
        for bad in [
            "",
            "com",
            "localhost",
            "intranet",
            "127.0.0.1",
            "10.0.0.8",
            "192.168.1.1",
            "2130706433",
            "127.1",
            "0x7f.0x0.0x0.0x1",
            "127.0.0.0x1",
            "::1",
            "[::1]",
            "a..com",
            ".boundrift.com",
            "boundrift.com.",
            "Boundrift.com",
            "boundrift.com:443",
            "boundrift.com:8080",
            "boundrift.com/a",
            "https://boundrift.com",
            "*.boundrift.com",
            "bound rift.com",
            "bound_rift.com",
            "-a.com",
            "a-.com",
            "a.com\n",
            "bücher.de",
            "user\u{40}boundrift.com",
            "printer.local",
            "db.internal",
            "app.localhost",
            "mandalia.localhost",
            "nas.lan",
            "router.home.arpa",
            "x.test",
        ] {
            assert!(check_host(bad).is_err(), "{bad:?}");
        }
        assert!(check_host(&format!("{}.com", "a".repeat(64))).is_err());
        assert!(check_host(&format!("{}com", "abcdefgh.".repeat(30))).is_err());
    }

    #[test]
    fn a_source_covers_the_names_below_it_and_no_others() {
        for host in ["boundrift.com", "www.boundrift.com", "a.b.boundrift.com"] {
            assert!(covers("boundrift.com", host), "{host}");
        }
        for host in ["evilboundrift.com", "boundrift.com.evil.com", "boundrift.co", "rift.com", "com"] {
            assert!(!covers("boundrift.com", host), "{host}");
        }
        assert!(!covers("www.boundrift.com", "boundrift.com"));
    }
}
