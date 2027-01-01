#[cfg(test)]
// mandalia and its products at the phone address, over real connections and a real database.
use crate::access::{Access, COOKIE};
use crate::server::{App, router};
use domain::RunState;
use engine::{Config, Engine, FIRST_PORT, Phone};
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Once};
use store::Product;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpSocket, TcpStream};

/// Made up, like the login. The addresses stand for the Tailscale container and for any other.
const HOST: &str = "mac.tail1234.ts.net";
const LOGIN: &str = "will@example.com";
const TAILSCALE: &str = "127.0.0.5";
const OTHER: &str = "127.0.0.6";
const COMPUTER: &str = "localhost:7700";

pub async fn head(c: &mut TcpStream) -> String {
    let mut got = Vec::new();
    while !got.ends_with(b"\r\n\r\n") {
        got.push(c.read_u8().await.unwrap());
    }
    String::from_utf8(got).unwrap()
}

/// A product like the person's: it accepts only a local Host and an Origin that is its own. It
/// answers with what it was asked, `/moved` sends on to its own full address, and a two-way
/// connection gives back what it is sent.
async fn stand_in(mut c: TcpStream) {
    let asked = head(&mut c).await;
    let value = |name: &str| asked.lines().filter_map(|l| l.split_once(": ")).find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.to_owned());
    let host = value("host").unwrap_or_default();
    let name = host.split(':').next().unwrap_or_default();
    let ours = (name == "localhost" || name.ends_with(".localhost") || name == "127.0.0.1") && value("origin").is_none_or(|o| o == format!("http://{host}"));
    let answer = if !ours {
        "HTTP/1.1 403 Forbidden\r\ncontent-length: 7\r\nconnection: close\r\n\r\nguarded".into()
    } else if value("upgrade").is_some() {
        c.write_all(b"HTTP/1.1 101 Switching Protocols\r\nconnection: upgrade\r\nupgrade: websocket\r\n\r\n").await.unwrap();
        let (mut from, mut to) = c.split();
        let _ = tokio::io::copy(&mut from, &mut to).await;
        return;
    } else if asked.starts_with("GET /moved ") {
        format!("HTTP/1.1 302 Found\r\nlocation: http://{host}/there?a=1\r\ncontent-length: 0\r\nconnection: close\r\n\r\n")
    } else {
        format!("HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{asked}", asked.len())
    };
    c.write_all(answer.as_bytes()).await.unwrap();
}

/// One for all tests, on a thread of its own so that it outlives each.
fn products_answer() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let l = std::net::TcpListener::bind(("127.0.0.78", 3000)).unwrap();
        l.set_nonblocking(true).unwrap();
        std::thread::spawn(move || {
            tokio::runtime::Runtime::new().unwrap().block_on(async {
                let l = TcpListener::from_std(l).unwrap();
                while let Ok((c, _)) = l.accept().await {
                    tokio::spawn(stand_in(c));
                }
            })
        });
    });
}

pub struct World {
    pub e: Arc<Engine>,
    pub access: Arc<Access>,
    at: SocketAddr,
    pub books: Product,
    pub games: Product,
}

fn phone() -> Option<Phone> {
    Some(Phone { host: HOST.into(), login: LOGIN.into(), from: TAILSCALE.parse().unwrap() })
}

pub async fn world(name: &str) -> World {
    products_answer();
    let server = std::env::var("TEST_DATABASE_URL").expect("run these with sh tools/database-tests.sh");
    let mut c = <sqlx::PgConnection as sqlx::Connection>::connect(&server).await.unwrap();
    sqlx::query(sqlx::AssertSqlSafe(format!("create database {name}"))).execute(&mut c).await.unwrap();
    let (address, options) = server.split_once('?').unwrap_or((&server, ""));
    let store = store::Store::open(&format!("{}/{name}?{options}", address.rsplit_once('/').unwrap().0)).await.unwrap();
    let base = std::env::temp_dir().join(format!("mandalia-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    for d in ["secrets", "pages", "products"] {
        std::fs::create_dir_all(base.join(d)).unwrap();
    }
    std::fs::write(base.join("pages/index.html"), "mandalia's page").unwrap();
    let config =
        Config { name: "t".into(), data: base.clone(), products: base.join("products"), step_image: "step:1".into(), template: base.clone(), scripted: true, port: 7700, claude_of: "t".into() };
    let mut e = Engine::new(store, config);
    // No product has a container of its own here.
    Arc::get_mut(&mut e).unwrap().docker.program = vec!["true".into()];
    let mut made = Vec::new();
    for (key, name) in [("BKS", "books"), ("GMS", "games")] {
        let p = e.store.adopt_product(key, name, name, "abc", true).await.unwrap();
        e.store.run_state(p.id, RunState::Running).await.unwrap();
        made.push(e.store.product_by_id(p.id).await.unwrap());
    }
    let access = Arc::new(Access::load(&base).await.unwrap());
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = l.local_addr().unwrap();
    let app = router(App { engine: e.clone(), access: access.clone() }, base.join("pages").to_str().unwrap());
    tokio::spawn(async move { axum::serve(l, app.into_make_service_with_connect_info::<SocketAddr>()).await });
    let games = made.pop().unwrap();
    World { e, access, at, books: made.pop().unwrap(), games }
}

impl World {
    pub async fn connect(&self, from: &str) -> TcpStream {
        let s = TcpSocket::new_v4().unwrap();
        s.bind(SocketAddr::new(from.parse::<IpAddr>().unwrap(), 0)).unwrap();
        s.connect(self.at).await.unwrap()
    }

    /// The whole answer to `what`, such as `GET /`.
    pub async fn send(&self, from: &str, what: &str, host: &str, headers: &[(&str, &str)]) -> String {
        let mut c = self.connect(from).await;
        let headers: String = headers.iter().map(|(n, v)| format!("{n}: {v}\r\n")).collect();
        c.write_all(format!("{what} HTTP/1.1\r\nHost: {host}\r\n{headers}content-length: 0\r\nConnection: close\r\n\r\n").as_bytes()).await.unwrap();
        let mut got = String::new();
        c.read_to_string(&mut got).await.unwrap();
        got
    }

    /// From the person's phone: through the container, with their login.
    async fn phone(&self, what: &str, host: &str, headers: &[(&str, &str)]) -> String {
        self.send(TAILSCALE, what, host, &[&[("Tailscale-User-Login", LOGIN)], headers].concat()).await
    }

    async fn computer(&self, what: &str, host: &str) -> String {
        let pass = format!("mandalia_entry_7700={}", self.access.pass(self.books.id));
        let cookie = format!("{COOKIE}={}; {pass}", self.access.session());
        self.send("127.0.0.1", what, host, &[("Cookie", &cookie)]).await
    }
}

/// The host and port of a product at the phone.
fn port_of(p: &Product) -> String {
    format!("{HOST}:{}", FIRST_PORT + p.id)
}

pub fn status(answer: &str) -> &str {
    answer.split(' ').nth(1).unwrap_or("")
}

#[tokio::test]
#[ignore = "needs a database: sh tools/database-tests.sh"]
async fn with_a_phone_address_set_a_request_from_the_tailscale_container_with_the_stored_login_gets_mandalia_on_443_and_the_right_product_on_its_port_also_after_that_product_was_renamed() {
    let w = world("phone_reaches").await;
    w.e.set_phone(phone());
    for host in [HOST.to_owned(), format!("{HOST}:443"), HOST.to_uppercase()] {
        assert!(w.phone("GET /", &host, &[]).await.ends_with("mandalia's page"), "{host}");
        assert_eq!(status(&w.phone("GET /api/v1/views", &host, &[]).await), "200", "{host}");
    }
    for p in [&w.books, &w.games] {
        let said = w.phone("GET /a?b=1", &port_of(p), &[]).await;
        assert!(said.contains("GET /a?b=1 ") && said.contains(&format!("host: {}.localhost:7700", p.slug)), "{said}");
    }
    w.e.store.rename_product(w.games.id, "Chess night", None).await.unwrap();
    let said = w.phone("GET /", &port_of(&w.games), &[]).await;
    assert!(said.contains("host: chess-night.localhost:7700"), "{said}");
    // Streams stay open, and two-way connections work.
    let mut c = w.connect(TAILSCALE).await;
    c.write_all(format!("GET /api/v1/stream HTTP/1.1\r\nHost: {HOST}\r\nTailscale-User-Login: {LOGIN}\r\n\r\n").as_bytes()).await.unwrap();
    assert!(head(&mut c).await.contains("text/event-stream"));
    let (host, mut c) = (port_of(&w.books), w.connect(TAILSCALE).await);
    let ask = format!("GET /live HTTP/1.1\r\nHost: {host}\r\nTailscale-User-Login: {LOGIN}\r\nOrigin: https://{host}\r\nConnection: upgrade\r\nUpgrade: websocket\r\n\r\n");
    c.write_all(ask.as_bytes()).await.unwrap();
    assert_eq!(status(&head(&mut c).await), "101");
    c.write_all(b"ping").await.unwrap();
    let mut back = [0; 4];
    c.read_exact(&mut back).await.unwrap();
    assert_eq!(&back, b"ping");
}

#[tokio::test]
#[ignore = "needs a database: sh tools/database-tests.sh"]
async fn the_same_request_is_refused_from_any_other_ip_address_with_another_login_without_a_login_and_when_no_phone_address_is_set() {
    let w = world("phone_refuses").await;
    let login = ("Tailscale-User-Login", LOGIN);
    let hosts = [HOST.to_owned(), port_of(&w.books)];
    for host in &hosts {
        assert_eq!(status(&w.send(TAILSCALE, "GET /", host, &[login]).await), "421", "{host}");
    }
    w.e.set_phone(phone());
    for host in &hosts {
        assert_eq!(status(&w.send(TAILSCALE, "GET /", host, &[login]).await), "200", "{host}");
        assert_eq!(status(&w.send(OTHER, "GET /", host, &[login]).await), "403", "{host}");
        assert_eq!(status(&w.send("127.0.0.1", "GET /", host, &[login]).await), "403", "{host}");
        assert_eq!(status(&w.send(TAILSCALE, "GET /", host, &[("Tailscale-User-Login", "eve@example.com")]).await), "403", "{host}");
        assert_eq!(status(&w.send(TAILSCALE, "GET /", host, &[]).await), "403", "{host}");
        assert_eq!(status(&w.send(TAILSCALE, "GET /", host, &[login, ("Tailscale-User-Login", "eve@example.com")]).await), "403", "{host}");
    }
    // Through the container no other name opens anything, though it passes on what the asker wrote.
    for host in ["localhost:7700", "books.localhost:7700", "other.tail1234.ts.net"] {
        for headers in [vec![], vec![login]] {
            assert_eq!(status(&w.send(TAILSCALE, "GET /", host, &headers).await), "403", "{host}");
        }
    }
    // A port that is no product's, and another name altogether.
    assert_eq!(status(&w.send(TAILSCALE, "GET /", &format!("{HOST}:9999"), &[login]).await), "404");
    assert_eq!(status(&w.send(OTHER, "GET /", "other.tail1234.ts.net", &[login]).await), "421");
    w.e.set_phone(None);
    assert_eq!(status(&w.send(TAILSCALE, "GET /", HOST, &[login]).await), "421");
}

#[tokio::test]
#[ignore = "needs a database: sh tools/database-tests.sh"]
async fn a_write_from_a_product_s_port_at_the_phone_address_is_refused_the_mandalia_cookie_is_neither_set_nor_accepted_there_and_products_are_not_sent_the_tailscale_headers() {
    let w = world("phone_writes").await;
    w.e.set_phone(phone());
    let own = format!("https://{HOST}");
    let product = format!("https://{}", port_of(&w.books));
    for origin in [Some(product.as_str()), Some("http://localhost:7700"), Some("null"), None] {
        let headers: Vec<_> = origin.map(|o| ("Origin", o)).into_iter().collect();
        assert_eq!(status(&w.phone("POST /api/v1/pause", HOST, &headers).await), "403", "{origin:?}");
    }
    assert_eq!(status(&w.phone("POST /api/v1/pause", HOST, &[("Origin", &own)]).await), "200");
    // The cookie: not handed out by a link, and worth nothing without the login.
    let link = w.access.new_code(None);
    let entered = w.phone(&format!("GET /enter?k={link}"), HOST, &[]).await;
    assert!(status(&entered) == "303" && !entered.to_lowercase().contains("set-cookie"), "{entered}");
    let cookie = format!("{COOKIE}={}", w.access.session());
    assert_eq!(status(&w.send(TAILSCALE, "GET /api/v1/views", HOST, &[("Cookie", &cookie)]).await), "403");
    let said = w.phone("GET /", &port_of(&w.books), &[("Tailscale-User-Name", "Will"), ("Tailscale-User-Profile-Pic", "x")]).await;
    assert!(status(&said) == "200" && !said.to_lowercase().contains("tailscale"), "{said}");
}

#[tokio::test]
#[ignore = "needs a database: sh tools/database-tests.sh"]
async fn opened_at_the_phone_address_every_link_and_redirect_to_a_product_uses_its_https_address_there_opened_at_localhost_all_links_are_as_before() {
    let w = world("phone_links").await;
    w.e.set_phone(phone());
    let path = format!("GET /api/v1/products/{}", w.books.key);
    let there = w.phone(&path, HOST, &[]).await;
    assert!(there.contains(&format!("\"address\":\"https://{}\"", port_of(&w.books))), "{there}");
    let here = w.computer(&path, COMPUTER).await;
    assert!(here.contains("\"address\":\"http://books.localhost:7700\""), "{here}");
    // A product that sends the browser to its own full address.
    let there = w.phone("GET /moved", &port_of(&w.books), &[]).await;
    assert!(there.contains(&format!("location: https://{}/there?a=1\r\n", port_of(&w.books))), "{there}");
    let here = w.computer("GET /moved", "books.localhost:7700").await;
    assert!(here.contains("location: http://books.localhost:7700/there?a=1\r\n"), "{here}");
    // An old name leads to the new one on the computer; at the phone the port stays.
    w.e.store.rename_product(w.books.id, "Library", None).await.unwrap();
    let here = w.computer("GET /x", "books.localhost:7700").await;
    assert!(here.contains("location: http://library.localhost:7700/x\r\n"), "{here}");
    assert_eq!(status(&w.phone("GET /x", &port_of(&w.books), &[]).await), "200");
}

#[tokio::test]
#[ignore = "needs a database: sh tools/database-tests.sh"]
async fn a_product_that_accepts_only_its_own_localhost_name_as_host_and_origin_answers_reads_and_writes_from_its_page_at_the_phone_address_and_still_refuses_a_write_from_another_product_s_page() {
    let w = world("phone_guard").await;
    w.e.set_phone(phone());
    let host = port_of(&w.books);
    let own = format!("https://{host}");
    for (what, headers) in [("GET /", vec![]), ("GET /", vec![("Origin", own.as_str())]), ("POST /save", vec![("Origin", own.as_str())]), ("DELETE /one", vec![("Origin", own.as_str())])] {
        let said = w.phone(what, &host, &headers).await;
        assert!(status(&said) == "200" && said.contains("host: books.localhost:7700"), "{what}: {said}");
        assert!(headers.is_empty() || said.contains("origin: http://books.localhost:7700"), "{what}: {said}");
    }
    let other = format!("https://{}", port_of(&w.games));
    for origin in [Some(other.as_str()), Some("http://books.localhost:7700"), Some(&format!("https://{HOST}")), None] {
        let headers: Vec<_> = origin.map(|o| ("Origin", o)).into_iter().collect();
        let said = w.phone("POST /save", &host, &headers).await;
        assert!(status(&said) == "403" && !said.contains("guarded"), "mandalia refuses it itself, {origin:?}: {said}");
    }
    // A read keeps the foreign name, for the product's own guard; a two-way connection is no read.
    assert!(w.phone("GET /", &host, &[("Origin", &other)]).await.ends_with("guarded"));
    let two_way = w.phone("GET /live", &host, &[("Origin", &other), ("Upgrade", "websocket")]).await;
    assert!(status(&two_way) == "403" && !two_way.contains("guarded"), "{two_way}");
}

#[tokio::test]
#[ignore = "needs a database: sh tools/database-tests.sh"]
async fn mandalia_open_short_name_leads_to_the_product_s_localhost_address_from_the_computer_and_to_its_phone_address_from_the_phone() {
    let w = world("phone_open").await;
    w.e.set_phone(phone());
    w.e.store.rename_product(w.games.id, "Chess night", None).await.unwrap();
    let there = format!("location: https://{}/\r\n", port_of(&w.games));
    for short in ["games", "chess-night"] {
        let what = format!("GET /_mandalia/open/{short}");
        let here = w.computer(&what, "books.localhost:7700").await;
        assert!(status(&here) == "303" && here.contains("location: http://chess-night.localhost:7700/\r\n"), "{here}");
        let phone = w.phone(&what, &port_of(&w.books), &[]).await;
        assert!(status(&phone) == "303" && phone.contains(&there), "{phone}");
    }
    // Answered by mandalia, whatever the product would say and however it stands.
    w.e.store.run_state(w.books.id, RunState::Stopped).await.unwrap();
    assert!(w.phone("GET /_mandalia/open/games", &port_of(&w.books), &[]).await.contains(&there));
    assert_eq!(status(&w.phone("GET /_mandalia/open/nothing", &port_of(&w.books), &[]).await), "404");
}
