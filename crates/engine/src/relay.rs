//! The only way out for a step: `CONNECT` to a name on port 443, and nothing else but `GET /trouble`,
//! which tells a step what it asked for in vain. Every step
//! reaches the fixed names. One whose product has sources or uses a published package reaches those
//! too, and is known by the
//! relay's own address on which it arrives, on the network that only it shares with the relay.
use anyhow::Result;
use domain::HOSTS;
use domain::sources::{check_host, covers};
use std::collections::BTreeMap;
use std::net::IpAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream, lookup_host};
use tokio::sync::watch;

pub const PORT: u16 = 3128;
/// Where the engine's list is taken in. On the loopback only, so that no step can say anything here.
const CONTROL: u16 = 3129;

/// The sources of each step that has some, by the relay's address on that step's network. It is
/// held in memory only: after a restart a step reaches the fixed names until it is told again.
pub type Table = BTreeMap<IpAddr, Vec<String>>;
/// What each step last asked for in vain, by the relay's address on its network: "unreached" for a
/// permitted host, "refused" for any other. Held until the step reads it with `GET /trouble`.
pub(crate) type Trouble = Arc<Mutex<BTreeMap<IpAddr, BTreeMap<String, &'static str>>>>;

pub async fn serve() -> Result<()> {
    let l = TcpListener::bind(("0.0.0.0", PORT)).await?;
    let control = TcpListener::bind(("127.0.0.1", CONTROL)).await?;
    let (tell, table) = watch::channel(Table::new());
    tokio::spawn(async move {
        loop {
            match control.accept().await {
                Ok((c, _)) => {
                    if let Err(e) = take(c, &tell).await {
                        eprintln!("relay: the list was not taken: {e:#}");
                    }
                }
                Err(e) => eprintln!("relay: {e}"),
            }
        }
    });
    relay(l, table).await
}

pub(crate) async fn relay(l: TcpListener, table: watch::Receiver<Table>) -> Result<()> {
    let trouble = Trouble::default();
    loop {
        let (c, _) = l.accept().await?;
        let (table, trouble) = (table.clone(), trouble.clone());
        tokio::spawn(async move {
            if let Err(e) = one(c, table, trouble).await {
                eprintln!("relay: {e:#}");
            }
        });
    }
}

/// Keeps how asking for `host` ended, or forgets the host when it was reached. A step cannot fill the memory.
fn note(trouble: &Trouble, here: IpAddr, host: &str, state: Option<&'static str>) {
    let mut all = trouble.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let own = all.entry(here).or_default();
    match state {
        Some(state) if host.len() < 254 && (own.len() < 100 || own.contains_key(host)) => drop(own.insert(host.to_owned(), state)),
        _ => drop(own.remove(host)),
    }
}

/// Takes a whole new table in place of the one before.
async fn take(mut c: TcpStream, tell: &watch::Sender<Table>) -> Result<()> {
    let mut said = vec![];
    let mut some = (&mut c).take(1_000_000);
    let read = some.read_to_end(&mut said);
    tokio::time::timeout(Duration::from_secs(10), read).await??;
    let mut table: Table = serde_json::from_slice(&said)?;
    table.values_mut().for_each(|names| names.retain(|n| check_host(n).is_ok()));
    tell.send_replace(table);
    c.write_all(b"ok").await?;
    Ok(())
}

/// Hands a table to the relay that runs here. Run inside its container by the engine.
pub async fn give(mut table: impl tokio::io::AsyncRead + Unpin) -> Result<()> {
    let mut c = TcpStream::connect(("127.0.0.1", CONTROL)).await?;
    tokio::io::copy(&mut table, &mut c).await?;
    c.shutdown().await?;
    let mut answer = String::new();
    c.read_to_string(&mut answer).await?;
    anyhow::ensure!(answer == "ok", "the relay did not take the list");
    Ok(())
}

/// Whether the step that arrives at `at` may reach `host`.
fn may(table: &Table, at: IpAddr, host: &str) -> bool {
    HOSTS.contains(&host) || check_host(host).is_ok() && table.get(&at).is_some_and(|own| own.iter().any(|name| covers(name, host)))
}

/// The host asked for, when it may be reached. Otherwise what was asked for, to be named.
pub(crate) fn allowed(table: &Table, at: IpAddr, head: &str) -> Result<String, String> {
    let mut w = head.split_whitespace();
    let (method, target) = (w.next().unwrap_or(""), w.next().unwrap_or(""));
    if method != "CONNECT" {
        return Err(format!("{method} {target}"));
    }
    target.strip_suffix(":443").filter(|host| may(table, at, host)).map(str::to_owned).ok_or_else(|| target.trim_end_matches(":443").to_owned())
}

fn public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(a) => {
            !(a.is_private() || a.is_loopback() || a.is_link_local() || a.is_unspecified() || a.is_multicast() || a.is_broadcast() || a.octets()[0] == 100 && (64..128).contains(&a.octets()[1]))
        }
        IpAddr::V6(a) => !(a.is_loopback() || a.is_unspecified() || a.is_multicast() || a.is_unique_local() || a.is_unicast_link_local() || a.to_ipv4_mapped().is_some()),
    }
}

async fn one(mut c: TcpStream, mut table: watch::Receiver<Table>, trouble: Trouble) -> Result<()> {
    let here = c.local_addr()?.ip();
    let mut head = vec![];
    let read = async {
        let mut b = [0u8; 512];
        while !head.windows(4).any(|w| w == b"\r\n\r\n") {
            let n = c.read(&mut b).await?;
            if n == 0 || head.len() > 8192 {
                anyhow::bail!("bad request");
            }
            head.extend_from_slice(&b[..n]);
        }
        Ok(())
    };
    tokio::time::timeout(Duration::from_secs(10), read).await??;
    let head = String::from_utf8_lossy(&head);
    // Only the asking step's own, and only once.
    if head.starts_with("GET /trouble ") {
        let own = serde_json::to_string(&trouble.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(&here).unwrap_or_default())?;
        c.write_all(format!("HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{own}", own.len()).as_bytes()).await?;
        return Ok(());
    }
    let asked = allowed(&table.borrow(), here, &head);
    let host = match asked {
        Ok(h) => h,
        Err(what) => {
            eprintln!("relay: refused {what}");
            note(&trouble, here, &what, Some("refused"));
            c.write_all(b"HTTP/1.1 403 Forbidden\r\ncontent-length: 0\r\n\r\n").await?;
            return Ok(());
        }
    };
    // The address that was checked is the one connected to.
    let reach = async { TcpStream::connect(lookup_host((host.as_str(), 443)).await.ok()?.find(|a| public(a.ip()))?).await.ok() };
    // An answer, never a dropped connection: a tool's words for that do not tell an outage from a fault of the work.
    let Ok(Some(mut up)) = tokio::time::timeout(Duration::from_secs(15), reach).await else {
        note(&trouble, here, &host, Some("unreached"));
        c.write_all(b"HTTP/1.1 502 Bad Gateway\r\ncontent-length: 0\r\n\r\n").await?;
        anyhow::bail!("{host} could not be reached");
    };
    note(&trouble, here, &host, None);
    c.write_all(b"HTTP/1.1 200 OK\r\n\r\n").await?;
    // A source that is taken away is closed for what is already open, too.
    let gone = async {
        if table.wait_for(|t| !may(t, here, &host)).await.is_err() {
            std::future::pending::<()>().await;
        }
    };
    tokio::select! {
        _ = tokio::io::copy_bidirectional(&mut c, &mut up) => {}
        () = gone => {}
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_listed_names_on_the_secure_port() {
        let (none, at) = (Table::new(), "172.20.0.2".parse().unwrap());
        assert!(allowed(&none, at, "CONNECT api.anthropic.com:443 HTTP/1.1").is_ok());
        for bad in [
            "CONNECT api.anthropic.com:80 HTTP/1.1",
            "CONNECT evil-api.anthropic.com:443 HTTP/1.1",
            "CONNECT api.anthropic.com.evil.com:443 HTTP/1.1",
            "GET http://api.anthropic.com/ HTTP/1.1",
            "CONNECT 10.0.0.1:443 HTTP/1.1",
        ] {
            assert!(allowed(&none, at, bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_step_reaches_only_the_sources_of_its_own_product() {
        let [mine, other, unknown]: [IpAddr; 3] = ["172.20.0.2", "172.21.0.2", "172.22.0.2"].map(|a| a.parse().unwrap());
        let table = Table::from([(mine, vec!["boundrift.com".to_owned()]), (other, vec!["open-meteo.com".to_owned()])]);
        let asks = |at, target: &str| allowed(&table, at, &format!("CONNECT {target} HTTP/1.1")).is_ok();
        assert!(asks(mine, "boundrift.com:443") && asks(mine, "www.boundrift.com:443") && asks(other, "api.open-meteo.com:443"));
        assert!(!asks(mine, "open-meteo.com:443") && !asks(other, "boundrift.com:443") && !asks(unknown, "boundrift.com:443"));
        for bad in ["evilboundrift.com:443", "boundrift.com:80", "boundrift.com:8443", "boundrift.com", "x.127.0.0.1:443", "a\u{40}boundrift.com:443", "evil.com/.boundrift.com:443"] {
            assert!(!asks(mine, bad), "{bad}");
        }
        for at in [mine, other, unknown] {
            assert!(asks(at, "api.anthropic.com:443") && asks(at, "registry.npmjs.org:443"));
        }
    }

    /// What the relay answers to `head`, asked at `to`.
    async fn ask(to: std::net::SocketAddr, head: &str) -> String {
        let mut c = TcpStream::connect(to).await.unwrap();
        c.write_all(format!("{head} HTTP/1.1\r\n\r\n").as_bytes()).await.unwrap();
        let mut said = String::new();
        c.read_to_string(&mut said).await.unwrap();
        said
    }

    #[tokio::test]
    async fn the_relay_says_what_it_could_not_reach_and_what_it_refused() {
        let l = TcpListener::bind(("0.0.0.0", 0)).await.unwrap();
        let port = l.local_addr().unwrap().port();
        // Two steps: each knows the relay by another address.
        let [mine, other] = ["127.0.0.1", "127.0.0.2"].map(|a| std::net::SocketAddr::new(a.parse().unwrap(), port));
        let (_tell, table) = watch::channel(Table::from([(mine.ip(), vec!["no-such-host.example.com".to_owned()])]));
        tokio::spawn(relay(l, table));
        assert!(ask(mine, "CONNECT no-such-host.example.com:443").await.starts_with("HTTP/1.1 502 Bad Gateway\r\n"));
        assert!(ask(mine, "CONNECT evil.example.org:443").await.starts_with("HTTP/1.1 403 "));
        // Permitted for the other step it is not, and a step sets nothing.
        assert!(ask(other, "CONNECT no-such-host.example.com:443").await.starts_with("HTTP/1.1 403 "));
        assert!(ask(mine, "POST /trouble").await.starts_with("HTTP/1.1 403 "));
        let list = |said: String| said.split_once("\r\n\r\n").unwrap().1.to_owned();
        assert_eq!(list(ask(other, "GET /trouble").await), r#"{"no-such-host.example.com":"refused"}"#);
        assert_eq!(list(ask(mine, "GET /trouble").await), r#"{"POST /trouble":"refused","evil.example.org":"refused","no-such-host.example.com":"unreached"}"#);
        // Once: it is empty afterwards.
        assert_eq!(list(ask(mine, "GET /trouble").await), "{}");
    }

    #[test]
    fn a_host_that_is_reached_later_is_no_trouble_and_the_list_has_an_end() {
        let (trouble, here) = (Trouble::default(), "172.20.0.2".parse().unwrap());
        note(&trouble, here, "registry.npmjs.org", Some("unreached"));
        note(&trouble, here, "pypi.org", Some("unreached"));
        note(&trouble, here, "registry.npmjs.org", None);
        assert_eq!(trouble.lock().unwrap()[&here].keys().collect::<Vec<_>>(), ["pypi.org"]);
        (0..200).for_each(|i| note(&trouble, here, &format!("{i}.example.com"), Some("refused")));
        note(&trouble, here, &"a".repeat(300), Some("refused"));
        assert_eq!(trouble.lock().unwrap()[&here].len(), 100);
    }

    #[tokio::test]
    async fn a_new_table_takes_the_place_of_the_one_before() {
        let l = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let (tell, table) = watch::channel(Table::from([("10.0.0.1".parse().unwrap(), vec!["old.com".to_owned()])]));
        let to = l.local_addr().unwrap();
        let send = tokio::spawn(async move {
            let mut c = TcpStream::connect(to).await.unwrap();
            c.write_all(br#"{"172.20.0.2":["boundrift.com","localhost","10.0.0.1"]}"#).await.unwrap();
            c.shutdown().await.unwrap();
            let mut said = String::new();
            c.read_to_string(&mut said).await.unwrap();
            said
        });
        take(l.accept().await.unwrap().0, &tell).await.unwrap();
        assert_eq!(send.await.unwrap(), "ok");
        assert_eq!(*table.borrow(), Table::from([("172.20.0.2".parse().unwrap(), vec!["boundrift.com".to_owned()])]));
    }

    #[test]
    fn a_name_that_points_inside_is_not_followed() {
        for bad in ["127.0.0.1", "10.1.2.3", "192.168.65.254", "172.17.0.1", "169.254.169.254", "100.64.0.1", "::1", "fd00::1", "::ffff:10.0.0.1"] {
            assert!(!public(bad.parse().unwrap()), "{bad}");
        }
        assert!(public("160.79.104.10".parse().unwrap()));
    }
}
