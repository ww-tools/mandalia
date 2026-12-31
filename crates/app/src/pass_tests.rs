#[cfg(test)]
// A product's address on this computer, over real connections and a real database.
use crate::access::COOKIE;
use crate::phone_tests::{World, head, status, world};
use std::collections::HashMap;
use tokio::io::AsyncWriteExt;

const BOOKS: &str = "books.localhost:7700";
const GAMES: &str = "games.localhost:7700";
const HOME: &str = "localhost:7700";
const PAGE: (&str, &str) = ("Accept", "text/html,*/*");

fn header<'a>(answer: &'a str, name: &str) -> Option<&'a str> {
    answer.split("\r\n\r\n").next()?.lines().filter_map(|l| l.split_once(": ")).find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v)
}

/// What the stand-in product says back is the request it got.
fn reached(answer: &str) -> bool {
    status(answer) == "200" && answer.contains("host: ")
}

fn pass(w: &World, product: i64) -> String {
    format!("mandalia_entry_7700={}", w.access.pass(product))
}

/// A browser: it keeps the cookies of each host apart, and goes where it is sent.
struct Browser<'a> {
    w: &'a World,
    cookies: HashMap<String, String>,
    keeps_passes: bool,
    went: Vec<String>,
}

impl<'a> Browser<'a> {
    fn let_in(w: &'a World) -> Self {
        let cookies = HashMap::from([(HOME.to_owned(), format!("{COOKIE}={}", w.access.session()))]);
        Browser { w, cookies, keeps_passes: true, went: Vec::new() }
    }

    async fn visit(&mut self, mut host: String, mut path: String) -> String {
        for _ in 0..8 {
            let cookie = self.cookies.get(&host).cloned().unwrap_or_default();
            let said = self.w.send("127.0.0.1", &format!("GET {path}"), &host, &[PAGE, ("Cookie", &cookie)]).await;
            if let Some(set) = header(&said, "set-cookie").filter(|_| self.keeps_passes) {
                self.cookies.insert(host.clone(), set.split(';').next().unwrap().to_owned());
            }
            let Some(to) = header(&said, "location") else { return said };
            self.went.push(to.to_owned());
            (host, path) = match to.strip_prefix("http://") {
                Some(rest) => rest.split_once('/').map(|(h, p)| (h.to_owned(), format!("/{p}"))).unwrap(),
                None => (host, to.to_owned()),
            };
        }
        panic!("sent back and forth: {:?}", self.went)
    }
}

#[tokio::test]
#[ignore = "needs a database: sh tools/database-tests.sh"]
async fn a_product_opens_only_with_a_pass() {
    let w = world("pass_needed").await;
    let session = format!("{COOKIE}={}", w.access.session());
    let other = format!("mandalia_entry_7701={}", w.access.pass(w.books.id));
    // From the computer's own address, as the browser and also a product with internet come, and from any other.
    for from in ["127.0.0.1", "127.0.0.6"] {
        for cookie in ["", &session, "mandalia_entry_7700=guess", &other] {
            let cookie = ("Cookie", cookie);
            let visit = w.send(from, "GET /a", BOOKS, &[cookie, PAGE]).await;
            assert!(status(&visit) == "303" && header(&visit, "location") == Some("http://localhost:7700/pass?to=books&at=%2Fa"), "{visit}");
            for (what, headers) in [
                ("GET /data", vec![]),
                ("POST /save", vec![PAGE]),
                ("PUT /upload", vec![]),
                ("DELETE /one", vec![]),
                ("OPTIONS /", vec![]),
                ("GET /favicon.ico", vec![]),
                ("GET /live", vec![("Upgrade", "websocket"), PAGE]),
            ] {
                let said = w.send(from, what, BOOKS, &[&headers[..], &[cookie]].concat()).await;
                assert_eq!(status(&said), "401", "{what}: {said}");
            }
            // What a browser says about the request counts before what it accepts.
            assert_eq!(status(&w.send(from, "GET /", BOOKS, &[cookie, PAGE, ("Sec-Fetch-Mode", "cors")]).await), "401");
        }
    }
    let pass = pass(&w, w.books.id);
    assert!(reached(&w.send("127.0.0.6", "POST /save", BOOKS, &[("Cookie", &pass)]).await));
}

#[tokio::test]
#[ignore = "needs a database: sh tools/database-tests.sh"]
async fn a_pass_opens_only_its_own_product() {
    let w = world("pass_own").await;
    let (books, games) = (pass(&w, w.books.id), pass(&w, w.games.id));
    assert_ne!(books, games);
    for (host, cookie, ok) in [(BOOKS, &books, true), (GAMES, &games, true), (GAMES, &books, false), (BOOKS, &games, false)] {
        assert_eq!(reached(&w.send("127.0.0.1", "GET /", host, &[("Cookie", cookie)]).await), ok, "{host} {cookie}");
    }
    let code = w.access.new_code(Some(w.books.id));
    let door = format!("GET /_mandalia/pass?k={code}&at=%2F");
    let used = async |host: &str| w.send("127.0.0.1", &door, host, &[]).await;
    assert!(header(&used(GAMES).await, "set-cookie").is_none(), "made for another");
    let first = used(BOOKS).await;
    let set = header(&first, "set-cookie").unwrap();
    assert!(set.starts_with(&books) && set.contains("HttpOnly") && set.contains("SameSite=Lax") && !set.contains("Domain"), "{set}");
    assert!(header(&used(BOOKS).await, "set-cookie").is_none(), "once");
    // A link into mandalia is no code for a product, nor the other way round.
    let link = w.access.new_code(None);
    assert!(header(&w.send("127.0.0.1", &format!("GET /_mandalia/pass?k={link}"), BOOKS, &[]).await, "set-cookie").is_none());
    let code = w.access.new_code(Some(w.books.id));
    assert!(header(&w.send("127.0.0.1", &format!("GET /enter?k={code}"), HOME, &[]).await, "set-cookie").is_none());
}

#[tokio::test]
#[ignore = "needs a database: sh tools/database-tests.sh"]
async fn a_product_never_sees_the_pass() {
    let w = world("pass_unseen").await;
    let pass = pass(&w, w.books.id);
    let theirs = "a=1; theme=\"dark mode\"; mandalia_entry_77000=not-ours; e=";
    for cookie in [format!("{pass}; {theirs}"), format!("{theirs}; {pass}"), format!("a=1; {pass}; theme=\"dark mode\"; mandalia_entry_77000=not-ours; mandalia_entry_7700=junk; e=")] {
        let said = w.send("127.0.0.1", "GET /", BOOKS, &[("Cookie", &cookie), ("Authorization", "Basic dXNlcg==")]).await;
        assert!(said.contains(&format!("cookie: {theirs}\r\n")) && said.contains("authorization: Basic dXNlcg==\r\n"), "{said}");
    }
    let said = w.send("127.0.0.1", "GET /", BOOKS, &[("Cookie", &pass)]).await;
    assert!(reached(&said) && !said.to_lowercase().contains("cookie"), "{said}");
    let said = w.send("127.0.0.1", "GET /", BOOKS, &[("Cookie", "z=2"), ("Cookie", &pass)]).await;
    assert!(said.contains("cookie: z=2\r\n") && !said.contains("mandalia_entry"), "{said}");
    let mut c = w.connect("127.0.0.1").await;
    c.write_all(format!("GET /live HTTP/1.1\r\nHost: {BOOKS}\r\nCookie: {pass}\r\nConnection: upgrade\r\nUpgrade: websocket\r\n\r\n").as_bytes()).await.unwrap();
    assert_eq!(status(&head(&mut c).await), "101");
}

#[tokio::test]
#[ignore = "needs a database: sh tools/database-tests.sh"]
async fn a_visit_returns_to_the_page_it_asked_for() {
    let w = world("pass_returns").await;
    let asked = "/a/b%20c?d=e+f&g=h%26i&at=//evil.example";
    let mut b = Browser::let_in(&w);
    let said = b.visit(BOOKS.into(), asked.into()).await;
    assert!(said.contains(&format!("GET {asked} HTTP/1.1\r\n")), "{said}");
    assert!(!b.went.is_empty() && b.went.iter().all(|to| to.starts_with("http://localhost:7700/") || to.starts_with("http://books.localhost:7700/")), "{:?}", b.went);
    // With the pass, nothing comes between.
    b.went.clear();
    assert!(reached(&b.visit(BOOKS.into(), "/next".into()).await) && b.went.is_empty());

    for at in ["//evil.example", "@evil.example", "https://evil.example/", ".evil.example", "%5C%5Cevil.example", ""] {
        let mut b = Browser::let_in(&w);
        b.visit(HOME.into(), format!("/pass?to=books&at={at}")).await;
        assert!(!b.went.is_empty() && b.went.iter().all(|to| to.starts_with("http://books.localhost:7700/")), "{at}: {:?}", b.went);
    }
    for to in ["evil.example", "books.localhost.evil.example", ""] {
        let said = Browser::let_in(&w).visit(HOME.into(), format!("/pass?to={to}&at=/")).await;
        assert!(status(&said) == "404" && header(&said, "location").is_none(), "{to}: {said}");
    }
    // A name it had before leads to the one it has now.
    w.e.store.rename_product(w.games.id, "Chess night", None).await.unwrap();
    let said = Browser::let_in(&w).visit(GAMES.into(), "/x?y=1".into()).await;
    assert!(said.contains("GET /x?y=1 ") && said.contains("host: chess-night.localhost:7700"), "{said}");

    // Not let in: from another site the session cookie is held back, so there is one button to go on.
    let ask = "/pass?to=books&at=%2Fp%3Fq%3D%22%3C";
    let away = w.send("127.0.0.1", &format!("GET {ask}"), HOME, &[("Sec-Fetch-Site", "cross-site")]).await;
    let on = format!("href=\"{}&amp;again=1\"", ask.replace('&', "&amp;"));
    assert!(status(&away) == "200" && away.contains(&on) && !away.contains("shortcut") && header(&away, "location").is_none(), "{away}");
    for (path, site) in [(ask.to_owned(), "none"), (format!("{ask}&again=1"), "same-origin")] {
        let said = w.send("127.0.0.1", &format!("GET {path}"), HOME, &[("Sec-Fetch-Site", site)]).await;
        assert!(status(&said) == "401" && said.contains("Open mandalia from its shortcut") && !said.contains("href=") && header(&said, "location").is_none(), "{said}");
    }
    // A browser that keeps no pass is told so, and is not sent round for ever.
    let mut b = Browser::let_in(&w);
    b.keeps_passes = false;
    let said = b.visit(BOOKS.into(), "/".into()).await;
    assert!(status(&said) == "401" && said.contains("Allow cookies") && b.went.len() == 3, "{said} {:?}", b.went);
}
