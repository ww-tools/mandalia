//! The only way out for a step: `CONNECT` to an exact name on port 443, and nothing else.
use anyhow::Result;
use std::net::IpAddr;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream, lookup_host};

pub const PORT: u16 = 3128;
pub const HOSTS: &[&str] = &["api.anthropic.com", "platform.claude.com", "registry.npmjs.org"];

pub async fn serve() -> Result<()> {
    let l = TcpListener::bind(("0.0.0.0", PORT)).await?;
    loop {
        let (c, _) = l.accept().await?;
        tokio::spawn(async move {
            if let Err(e) = one(c).await {
                eprintln!("relay: {e:#}");
            }
        });
    }
}

/// The host asked for, when it may be reached.
fn allowed(head: &str) -> Result<&'static str, String> {
    let mut w = head.split_whitespace();
    let (method, target) = (w.next().unwrap_or(""), w.next().unwrap_or(""));
    if method != "CONNECT" {
        return Err(format!("refused {method}"));
    }
    HOSTS.iter().find(|h| target.strip_prefix(**h) == Some(":443")).copied().ok_or_else(|| format!("refused {target}"))
}

fn public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(a) => {
            !(a.is_private() || a.is_loopback() || a.is_link_local() || a.is_unspecified() || a.is_multicast() || a.is_broadcast() || a.octets()[0] == 100 && (64..128).contains(&a.octets()[1]))
        }
        IpAddr::V6(a) => !(a.is_loopback() || a.is_unspecified() || a.is_multicast() || a.is_unique_local() || a.is_unicast_link_local() || a.to_ipv4_mapped().is_some()),
    }
}

async fn one(mut c: TcpStream) -> Result<()> {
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
    let host = match allowed(&String::from_utf8_lossy(&head)) {
        Ok(h) => h,
        Err(why) => {
            eprintln!("relay: {why}");
            c.write_all(b"HTTP/1.1 403 Forbidden\r\ncontent-length: 0\r\n\r\n").await?;
            return Ok(());
        }
    };
    // The address that was checked is the one connected to.
    let Some(at) = lookup_host((host, 443)).await?.find(|a| public(a.ip())) else { anyhow::bail!("{host} has no public address") };
    let mut up = tokio::time::timeout(Duration::from_secs(15), TcpStream::connect(at)).await??;
    c.write_all(b"HTTP/1.1 200 OK\r\n\r\n").await?;
    let _ = tokio::io::copy_bidirectional(&mut c, &mut up).await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_listed_names_on_the_secure_port() {
        assert!(allowed("CONNECT api.anthropic.com:443 HTTP/1.1").is_ok());
        for bad in [
            "CONNECT api.anthropic.com:80 HTTP/1.1",
            "CONNECT evil-api.anthropic.com:443 HTTP/1.1",
            "CONNECT api.anthropic.com.evil.com:443 HTTP/1.1",
            "GET http://api.anthropic.com/ HTTP/1.1",
            "CONNECT 10.0.0.1:443 HTTP/1.1",
        ] {
            assert!(allowed(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_name_that_points_inside_is_not_followed() {
        for bad in ["127.0.0.1", "10.1.2.3", "192.168.65.254", "172.17.0.1", "169.254.169.254", "100.64.0.1", "::1", "fd00::1", "::ffff:10.0.0.1"] {
            assert!(!public(bad.parse().unwrap()), "{bad}");
        }
        assert!(public("160.79.104.10".parse().unwrap()));
    }
}
