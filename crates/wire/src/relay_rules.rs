//! What the relay accepts: the head of a `CONNECT` request and the addresses a name may give.
//! Plain functions with no socket.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::str::FromStr;

/// Why the relay said no. Each has a status and plain words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Refusal {
    BadRequest,
    TooLarge,
    Slow,
    Method,
    Address,
    Host,
    Port,
    Private,
    Busy,
    Unreachable,
    ConnectTimeout,
    /// The caller is not on the network the relay serves. It is told nothing.
    Stranger,
}

impl Refusal {
    pub(crate) fn status(self) -> &'static str {
        match self {
            Self::BadRequest => "400 Bad Request",
            Self::TooLarge => "431 Request Header Fields Too Large",
            Self::Slow => "408 Request Timeout",
            Self::Method => "405 Method Not Allowed",
            Self::Address | Self::Host | Self::Port | Self::Private | Self::Stranger => {
                "403 Forbidden"
            }
            Self::Busy => "503 Service Unavailable",
            Self::Unreachable => "502 Bad Gateway",
            Self::ConnectTimeout => "504 Gateway Timeout",
        }
    }

    pub(crate) fn words(self) -> &'static str {
        match self {
            Self::BadRequest => "the request could not be read",
            Self::TooLarge => "the request is too long",
            Self::Slow => "the request took too long to arrive",
            Self::Method => "only CONNECT is passed on",
            Self::Address => "a name is needed, not an address",
            Self::Host => "this name is not on the list",
            Self::Port => "this port is not on the list",
            Self::Private => "this name points inside the local network",
            Self::Busy => "too many connections are open",
            Self::Unreachable => "the other side could not be reached",
            Self::ConnectTimeout => "the other side did not answer in time",
            Self::Stranger => "a caller that is not on this step's network",
        }
    }
}

/// The IPv4 addresses of one network, written `10.1.0.0/16`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Subnet {
    base: u32,
    mask: u32,
}

impl Subnet {
    pub(crate) fn contains(self, address: IpAddr) -> bool {
        match address.to_canonical() {
            IpAddr::V4(v4) => u32::from(v4) & self.mask == self.base,
            IpAddr::V6(_) => false,
        }
    }
}

impl FromStr for Subnet {
    type Err = ();

    fn from_str(text: &str) -> Result<Subnet, ()> {
        let (address, bits) = text.split_once('/').ok_or(())?;
        let address: Ipv4Addr = address.parse().map_err(|_| ())?;
        let bits: u32 = bits.parse().map_err(|_| ())?;
        // Everything is no network at all.
        if !(1..=32).contains(&bits) {
            return Err(());
        }
        let mask = u32::MAX << (32 - bits);
        Ok(Subnet {
            base: u32::from(address) & mask,
            mask,
        })
    }
}

/// True for a name made of the letters a host name has. Nothing else is ever logged as one.
pub(crate) fn is_name(host: &str) -> bool {
    !host.is_empty()
        && host.len() <= 253
        && host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
}

/// True for the ways an IPv4 address can be written where a name is expected (`10.1`,
/// `2130706433`, `0x7f.1`): a real name never ends in a number.
pub(crate) fn is_numeric(host: &str) -> bool {
    let last = host.trim_end_matches('.').rsplit('.').next().unwrap_or("");
    let lower = last.to_ascii_lowercase();
    lower.starts_with("0x") || (!last.is_empty() && last.bytes().all(|b| b.is_ascii_digit()))
}

fn port_of(text: &str) -> Option<u16> {
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse().ok().filter(|p| *p != 0)
}

/// The host and port of a `CONNECT` request. `head` is everything up to the empty line; header
/// lines are not looked at.
pub(crate) fn parse_head(head: &[u8]) -> Result<(String, u16), Refusal> {
    let end = head
        .windows(2)
        .position(|w| w == b"\r\n")
        .ok_or(Refusal::BadRequest)?;
    let line = std::str::from_utf8(&head[..end]).map_err(|_| Refusal::BadRequest)?;
    let mut parts = line.split(' ');
    let (Some(method), Some(target), Some(version), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err(Refusal::BadRequest);
    };
    if method.is_empty() || !matches!(version, "HTTP/1.1" | "HTTP/1.0") {
        return Err(Refusal::BadRequest);
    }
    if method != "CONNECT" {
        return Err(Refusal::Method);
    }
    let (host, port) = target.rsplit_once(':').ok_or(Refusal::BadRequest)?;
    let port = port_of(port).ok_or(Refusal::BadRequest)?;
    if let Some(inner) = host.strip_prefix('[').and_then(|h| h.strip_suffix(']')) {
        return Err(if inner.parse::<Ipv6Addr>().is_ok() {
            Refusal::Address
        } else {
            Refusal::BadRequest
        });
    }
    if !is_name(host) {
        return Err(Refusal::BadRequest);
    }
    if is_numeric(host) {
        return Err(Refusal::Address);
    }
    Ok((host.to_ascii_lowercase(), port))
}

/// True when an address is one of the public internet. Loopback, private, link-local, shared,
/// multicast, reserved and the forms that carry such an address inside are not.
pub(crate) fn is_public(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(v4) => public_v4(v4),
        IpAddr::V6(v6) => public_v6(v6),
    }
}

fn public_v4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    let reserved = a == 0
        || a >= 224
        || (a == 100 && (64..128).contains(&b))
        || (a == 192 && b == 0 && c == 0)
        || (a == 198 && (b == 18 || b == 19));
    !(reserved
        || ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || ip.is_documentation())
}

fn public_v6(ip: Ipv6Addr) -> bool {
    let s = ip.segments();
    // The well-known translation prefix carries an IPv4 address in its last 32 bits.
    if s[..6] == [0x64, 0xff9b, 0, 0, 0, 0] {
        let [.., a, b, c, d] = ip.octets();
        return public_v4(Ipv4Addr::new(a, b, c, d));
    }
    let global = s[0] & 0xe000 == 0x2000;
    let tunnelled = s[0] == 0x2002 || (s[0] == 0x2001 && s[1] == 0);
    let documentation = s[0] == 0x2001 && s[1] == 0x0db8;
    global && !tunnelled && !documentation
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn a_connect_line_gives_the_name_in_small_letters_and_the_port() {
        let head = b"CONNECT Api.Example.test:443 HTTP/1.1\r\nhost: x\r\n\r\n";
        assert_eq!(parse_head(head), Ok(("api.example.test".to_string(), 443)));
    }

    #[test]
    fn every_other_shape_is_refused_with_its_reason() {
        let cases = [
            ("GET http://a.test/ HTTP/1.1", Refusal::Method),
            ("connect a.test:443 HTTP/1.1", Refusal::Method),
            ("CONNECT 10.0.0.1:443 HTTP/1.1", Refusal::Address),
            ("CONNECT 127.1:443 HTTP/1.1", Refusal::Address),
            ("CONNECT 2130706433:443 HTTP/1.1", Refusal::Address),
            ("CONNECT 0x7f000001:443 HTTP/1.1", Refusal::Address),
            ("CONNECT [::1]:443 HTTP/1.1", Refusal::Address),
            ("CONNECT [zz]:443 HTTP/1.1", Refusal::BadRequest),
            ("CONNECT a.test HTTP/1.1", Refusal::BadRequest),
            ("CONNECT a.test:0 HTTP/1.1", Refusal::BadRequest),
            ("CONNECT a.test:+443 HTTP/1.1", Refusal::BadRequest),
            ("CONNECT a.test:70000 HTTP/1.1", Refusal::BadRequest),
            ("CONNECT u@a.test:443 HTTP/1.1", Refusal::BadRequest),
            ("CONNECT a.test:443 HTTP/2", Refusal::BadRequest),
            ("CONNECT  a.test:443 HTTP/1.1", Refusal::BadRequest),
        ];
        for (line, why) in cases {
            let head = format!("{line}\r\n\r\n");
            assert_eq!(parse_head(head.as_bytes()), Err(why), "{line}");
        }
    }

    #[test]
    fn only_public_addresses_count_as_public() {
        let inside = [
            "127.0.0.1",
            "10.1.2.3",
            "172.16.0.1",
            "192.168.1.1",
            "169.254.169.254",
            "100.64.0.1",
            "0.0.0.0",
            "224.0.0.1",
            "255.255.255.255",
            "192.0.0.8",
            "198.18.0.1",
            "::",
            "::1",
            "::ffff:127.0.0.1",
            "::ffff:10.0.0.1",
            "fe80::1",
            "fc00::1",
            "fd12:3456::1",
            "ff02::1",
            "64:ff9b::7f00:1",
            "2002:7f00:1::1",
            "2001::1",
        ];
        for text in inside {
            assert!(!is_public(text.parse().unwrap()), "{text}");
        }
        for text in [
            "93.184.216.34",
            "1.1.1.1",
            "2606:4700::1111",
            "64:ff9b::101:101",
        ] {
            assert!(is_public(text.parse().unwrap()), "{text}");
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases: 2000, failure_persistence: None, ..ProptestConfig::default() })]

        #[test]
        fn fuzz_the_head_parser_never_panics_and_passes_only_names(
            noise in proptest::collection::vec(any::<u8>(), 0..300),
            method in "(CONNECT|GET|)",
            target in prop_oneof![
                "[a-z0-9.\\[\\]:@_ -]{0,40}",
                // Mostly well formed, so that what is let through is really looked at.
                "[A-Za-z0-9._@-]{0,12}:[0-9]{0,6}",
                "\\[?[0-9a-fx.:]{0,14}\\]?:443",
            ],
        ) {
            let shaped = format!("{method} {target} HTTP/1.1\r\n\r\n");
            for head in [noise, shaped.into_bytes()] {
                if let Ok((host, port)) = parse_head(&head) {
                    prop_assert!(is_name(&host) && !is_numeric(&host));
                    prop_assert!(host.parse::<IpAddr>().is_err());
                    prop_assert!(port != 0);
                    prop_assert!(head.starts_with(b"CONNECT "));
                }
            }
        }

        #[test]
        fn fuzz_every_well_formed_name_and_port_is_read_back(
            name in "[A-Za-z][A-Za-z0-9_-]{0,20}(\\.[A-Za-wyz]{1,8}){0,3}",
            port in 1..=u16::MAX,
        ) {
            let head = format!("CONNECT {name}:{port} HTTP/1.1\r\nhost: x\r\n\r\n");
            prop_assert_eq!(parse_head(head.as_bytes()), Ok((name.to_ascii_lowercase(), port)));
        }
    }
}
