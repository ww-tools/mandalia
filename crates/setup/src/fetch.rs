//! Setup's one way onto the network: the `wire` client, with the timeouts
//! setup has always used and nothing followed unless the caller asks for it.

use std::time::Duration;
use wire::{Client, ClientLimits, Headers, Method, Outgoing, StreamReply, Target, WireError};

/// How long a connection may take to open.
const CONNECT: Duration = Duration::from_secs(15);
/// How long an answer, or silence in a download, may take.
const READ: Duration = Duration::from_secs(60);
/// The most redirects a download follows.
const MAX_REDIRECTS: usize = 5;
const AGENT: &str = concat!("mandalia-setup/", env!("CARGO_PKG_VERSION"));

/// The client every probe, check and download uses.
pub(crate) fn http_client() -> Result<Client, WireError> {
    Client::new(ClientLimits {
        connect: CONNECT,
        total: READ,
        stream_idle: READ,
        ..ClientLimits::default()
    })
}

/// What an address names, as the client wants it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    pub target: Target,
    /// Path and query, always starting with a slash.
    pub path: String,
}

/// Splits `http://host:port/path?query` or `https://...`. Addresses with a
/// user name or a bracketed host are not used by setup and are refused.
pub fn parse_url(url: &str) -> Result<Place, String> {
    let (secure, rest) = if let Some(rest) = url.strip_prefix("https://") {
        (true, rest)
    } else if let Some(rest) = url.strip_prefix("http://") {
        (false, rest)
    } else {
        return Err(format!("{url}: only http and https addresses are used"));
    };
    let rest = rest.split('#').next().unwrap_or_default();
    let (authority, path) = match rest.find(['/', '?']) {
        Some(at) => rest.split_at(at),
        None => (rest, ""),
    };
    if authority.is_empty() || authority.contains(['@', '[', ']']) {
        return Err(format!("{url}: not an address setup can reach"));
    }
    let default_port = if secure { 443 } else { 80 };
    let (host, port) = match authority.rsplit_once(':') {
        Some((host, port)) => (
            host,
            port.parse::<u16>()
                .map_err(|_| format!("{url}: the port is not a number"))?,
        ),
        None => (authority, default_port),
    };
    if host.is_empty() {
        return Err(format!("{url}: no host name"));
    }
    let path = if path.starts_with('/') {
        path.to_string()
    } else {
        format!("/{path}")
    };
    Ok(Place {
        target: if secure {
            Target::https(host, port)
        } else {
            Target::http(host, port)
        },
        path,
    })
}

/// The request setup sends: a GET with its user agent and the given lines.
fn get_request(path: &str, headers: &[(&str, &str)]) -> Outgoing {
    let mut request = Outgoing::get(path);
    request.method = Method::Get;
    request.headers = Headers::new().with("user-agent", AGENT);
    for (name, value) in headers {
        request.headers.set(name, *value);
    }
    request
}

/// One GET, any answer returned as it is. Nothing is followed, so a header
/// holding a credential goes to the one address given and nowhere else.
pub fn get(url: &str, headers: &[(&str, &str)]) -> Result<wire::Reply, String> {
    let place = parse_url(url)?;
    let client = http_client().map_err(|e| plain(&e))?;
    client
        .send(&place.target, get_request(&place.path, headers))
        .map_err(|e| plain(&e))
}

/// One GET whose body is read piece by piece. Redirects are followed, up to
/// five, and no header setup adds is passed on to another place.
pub(crate) fn open_following(url: &str) -> Result<StreamReply, String> {
    let client = http_client().map_err(|e| plain(&e))?;
    let mut place = parse_url(url)?;
    for _ in 0..=MAX_REDIRECTS {
        let reply = client
            .open(&place.target, get_request(&place.path, &[]))
            .map_err(|e| plain(&e))?;
        if !matches!(reply.status, 301 | 302 | 303 | 307 | 308) {
            return Ok(reply);
        }
        let Some(location) = reply.headers.get("location") else {
            return Ok(reply);
        };
        place = follow(&place, location)?;
    }
    Err("too many redirects".to_string())
}

/// Where a Location line leads from the place that sent it.
fn follow(from: &Place, location: &str) -> Result<Place, String> {
    if location.starts_with("http://") || location.starts_with("https://") {
        return parse_url(location);
    }
    let path = if location.starts_with('/') {
        location.to_string()
    } else {
        let base = from.path.split('?').next().unwrap_or("/");
        let dir = base.rsplit_once('/').map_or("", |(dir, _)| dir);
        format!("{dir}/{location}")
    };
    Ok(Place {
        target: from.target.clone(),
        path,
    })
}

/// A failure in words a beginner knows: the first part only, without the
/// technical text that may follow in brackets.
pub fn plain(error: &WireError) -> String {
    match error {
        WireError::Connect(_) => "could not connect".to_string(),
        WireError::Timeout(_) => "no answer in time".to_string(),
        WireError::Tls(text) => text.split(" (").next().unwrap_or(text).to_string(),
        WireError::Listen(_)
        | WireError::Remote(_)
        | WireError::Input(_)
        | WireError::TooLarge(_)
        | WireError::Unsupported(_)
        | WireError::Internal(_) => error.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_are_split_into_where_and_what() {
        let p = parse_url("https://api.example.com/v1/models?x=1#frag").unwrap();
        assert_eq!(p.target, Target::https("api.example.com", 443));
        assert_eq!(p.path, "/v1/models?x=1");
        let p = parse_url("http://127.0.0.1:8080").unwrap();
        assert_eq!(p.target, Target::http("127.0.0.1", 8080));
        assert_eq!(p.path, "/");
        let p = parse_url("http://h?q=1").unwrap();
        assert_eq!(p.path, "/?q=1");
    }

    #[test]
    fn addresses_setup_does_not_use_are_refused() {
        for bad in [
            "ftp://x/",
            "http://",
            "http://user@host/",
            "http://[::1]/",
            "http://h:notaport/",
            "no-scheme",
        ] {
            assert!(parse_url(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_redirect_is_resolved_from_the_place_that_sent_it() {
        let from = parse_url("https://a.example/dir/file?x=1").unwrap();
        assert_eq!(follow(&from, "/top").unwrap().path, "/top");
        assert_eq!(follow(&from, "next").unwrap().path, "/dir/next");
        let away = follow(&from, "http://b.example:81/z").unwrap();
        assert_eq!(away.target, Target::http("b.example", 81));
    }

    #[test]
    fn a_certificate_failure_shows_its_plain_words_only() {
        let e = WireError::Tls("the website's certificate has run out of date (Expired)".into());
        assert_eq!(plain(&e), "the website's certificate has run out of date");
    }
}
