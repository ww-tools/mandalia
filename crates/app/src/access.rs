//! Who may use the API: the person's own browser, let in by a link that works once, and the
//! command line. Other pages and the products themselves may not.
use anyhow::Result;
use axum::http::{HeaderMap, Method, header};
use sha2::{Digest, Sha256};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};
use std::{collections::HashMap, path::Path};

pub const COOKIE: &str = "mandalia";
const LINK_LIFE: Duration = Duration::from_secs(600);
/// A code for a product's pass is used at once, by the browser that was sent on with it.
const PASS_LIFE: Duration = Duration::from_secs(60);

pub struct Access {
    session: String,
    cli: String,
    /// Codes that work once: for mandalia itself, or for one product's pass.
    links: Mutex<HashMap<String, (Option<i64>, Instant)>>,
}

pub fn secret() -> String {
    let b: [u8; 32] = rand::random();
    b.iter().map(|b| format!("{b:02x}")).collect()
}

async fn kept(path: &Path) -> Result<String> {
    if let Ok(s) = tokio::fs::read_to_string(path).await
        && s.len() == 64
    {
        return Ok(s);
    }
    let s = secret();
    tokio::fs::write(path, &s).await?;
    let mut mode = tokio::fs::metadata(path).await?.permissions();
    std::os::unix::fs::PermissionsExt::set_mode(&mut mode, 0o600);
    tokio::fs::set_permissions(path, mode).await?;
    Ok(s)
}

pub fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0, |x, (a, b)| x | (a ^ b)) == 0
}

#[derive(Debug, PartialEq)]
pub enum Who {
    Person,
    CommandLine,
}

impl Access {
    pub async fn load(data: &Path) -> Result<Access> {
        let dir = data.join("secrets");
        Ok(Access { session: kept(&dir.join("session")).await?, cli: kept(&dir.join("cli")).await?, links: Mutex::default() })
    }

    pub fn session(&self) -> &str {
        &self.session
    }

    pub fn new_link(&self) -> String {
        self.new_code(None)
    }

    pub fn use_link(&self, s: &str) -> bool {
        self.use_code(s, None)
    }

    pub fn new_code(&self, product: Option<i64>) -> String {
        let s = secret();
        let mut l = self.links.lock().unwrap_or_else(PoisonError::into_inner);
        l.retain(|_, (_, t)| t.elapsed() < LINK_LIFE);
        l.insert(s.clone(), (product, Instant::now()));
        s
    }

    pub fn use_code(&self, s: &str, product: Option<i64>) -> bool {
        let mut l = self.links.lock().unwrap_or_else(PoisonError::into_inner);
        let life = if product.is_some() { PASS_LIFE } else { LINK_LIFE };
        let good = l.get(s).is_some_and(|(p, t)| *p == product && t.elapsed() < life);
        if good {
            l.remove(s);
        }
        good
    }

    /// What a browser holds for one product's address. It cannot be worked out from another's.
    pub fn pass(&self, product: i64) -> String {
        Sha256::digest(format!("pass {} {product}", self.session)).iter().map(|b| format!("{b:02x}")).collect()
    }

    pub fn who(&self, h: &HeaderMap) -> Option<Who> {
        let text = |n| h.get(n).and_then(|v| v.to_str().ok());
        if let Some(t) = text(header::AUTHORIZATION).and_then(|v| v.strip_prefix("Bearer ")) {
            return same(t.as_bytes(), self.cli.as_bytes()).then_some(Who::CommandLine);
        }
        let cookies = text(header::COOKIE)?;
        cookies.split(';').filter_map(|c| c.trim().split_once('=')).any(|(k, v)| k == COOKIE && same(v.as_bytes(), self.session.as_bytes())).then_some(Who::Person)
    }

    /// A page elsewhere can make a browser send requests here. Its address gives it away. `own` is
    /// mandalia's; at the phone's, which is https, a call that changes something has to name it.
    pub fn own_page(&self, h: &HeaderMap, method: &Method, own: &str) -> bool {
        match h.get(header::ORIGIN).map(|o| o.to_str().unwrap_or("odd")) {
            Some(o) => o == own,
            None => *method == Method::GET || !own.starts_with("https:") && !h.get("sec-fetch-site").is_some_and(|s| s == "cross-site" || s == "same-site"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn access() -> Access {
        Access { session: secret(), cli: secret(), links: Mutex::default() }
    }

    #[test]
    fn a_link_lets_in_once() {
        let a = access();
        let l = a.new_link();
        assert!(a.use_link(&l) && !a.use_link(&l));
    }

    #[test]
    fn a_product_page_cannot_write() {
        let a = access();
        let mut h = HeaderMap::new();
        for (origin, ok) in [("http://localhost:7700", true), ("http://pdf.localhost:7700", false), ("http://localhost:3000", false), ("null", false), ("https://evil.example", false)] {
            h.insert(header::ORIGIN, origin.parse().unwrap());
            assert_eq!(a.own_page(&h, &Method::POST, "http://localhost:7700"), ok, "{origin}");
        }
    }

    #[test]
    fn only_the_right_cookie_counts() {
        let a = access();
        let mut h = HeaderMap::new();
        h.insert(header::COOKIE, format!("x=1; {COOKIE}={}", a.session).parse().unwrap());
        assert_eq!(a.who(&h), Some(Who::Person));
        h.insert(header::COOKIE, format!("{COOKIE}={}", secret()).parse().unwrap());
        assert_eq!(a.who(&h), None);
    }
}
