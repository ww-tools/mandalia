//! The outside sites a product may reach. A name covers the names below it.
use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// Endings that never name a site on the public internet.
const RESERVED: &[&str] = &["local", "localhost", "localdomain", "internal", "intranet", "lan", "home", "corp", "private", "arpa", "test", "invalid", "example", "onion", "alt"];

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct Source {
    pub host: String,
    /// One plain sentence on what it is for.
    pub purpose: String,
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
