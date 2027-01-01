//! `http://<product>.localhost:7700`, and a product's port at the phone's address, go to that product.
use crate::access::Access;
use crate::entry;
use axum::http::{HeaderName, HeaderValue, Method, StatusCode, Uri, header};
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::{body::Body, extract::Request};
use domain::RunState;
use engine::{Engine, FIRST_PORT, manifest::PORT};
use hyper_util::client::legacy::{Client, connect::HttpConnector};
use hyper_util::rt::{TokioExecutor, TokioIo};
use std::{sync::OnceLock, time::Duration};
use store::Product;

static CLIENT: OnceLock<Client<HttpConnector, Body>> = OnceLock::new();

/// Petal's colors and fonts, taken when mandalia is built. These pages are served on a product's own
/// address, where nothing else of mandalia's can be fetched.
const TOKENS: &str = include_str!("../../../web/node_modules/petal/tokens.css");
/// Day or lamplight, as the computer says, before anything is painted.
pub const LIGHT: &str = "<script>document.documentElement.dataset.light=matchMedia('(prefers-color-scheme: dark)').matches?'lamplight':'day'</script>";
/// The one button of a page that has one, in the colors of Petal's main button.
const BUTTON: &str = "a.go{display:inline-block;padding:.6rem 1.5rem;border-radius:999px;background:var(--btn);color:var(--on-btn);text-decoration:none}a.go:hover{background:var(--btn-hover)}";

pub fn page(status: StatusCode, title: &str, text: &str, again: bool) -> Response {
    let refresh = if again { "<meta http-equiv=refresh content=2>" } else { "" };
    let safe = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;");
    (
        status,
        Html(format!(
            "<!doctype html><meta charset=utf-8><meta name=viewport content='width=device-width'>{refresh}<title>{0}</title>{LIGHT}<style>{TOKENS}body{{font:1.125rem/1.5 var(--serif);background:var(--ground);color:var(--ink);padding:12vh 8vw}}{BUTTON}</style><h1>{0}</h1><p>{1}</p>", // petal: a page with nothing to fetch
            safe(title),
            safe(text)
        )),
    )
        .into_response()
}

/// Passes a request on to the address it now names, also one that turns into a two-way
/// connection. None when nothing answers there.
pub async fn send(mut req: Request) -> Option<Response> {
    let upgrade = req.headers().contains_key(header::UPGRADE);
    let up = upgrade.then(|| hyper::upgrade::on(&mut req));
    let client = CLIENT.get_or_init(|| {
        let mut connect = HttpConnector::new();
        connect.set_connect_timeout(Some(Duration::from_secs(5)));
        Client::builder(TokioExecutor::new()).build(connect)
    });
    let mut res = client.request(req).await.ok()?;
    if let (Some(up), StatusCode::SWITCHING_PROTOCOLS) = (up, res.status()) {
        let down = hyper::upgrade::on(&mut res);
        tokio::spawn(async move {
            if let (Ok(a), Ok(b)) = tokio::join!(up, down) {
                let _ = tokio::io::copy_bidirectional(&mut TokioIo::new(a), &mut TokioIo::new(b)).await;
            }
        });
    }
    Some(res.map(Body::new))
}

async fn to_app(e: &Engine, p: &Product, mut req: Request) -> Option<Response> {
    // A test's apps are not there, so it answers for them.
    let host = if cfg!(test) { "127.0.0.78".into() } else { e.app_name(p) };
    let to = format!("http://{host}:{PORT}{}", req.uri().path_and_query().map_or("/", |x| x.as_str()));
    *req.uri_mut() = to.parse::<Uri>().ok()?;
    send(req).await
}

fn is_a(res: &Response, kind: &str) -> bool {
    res.headers().get(header::CONTENT_TYPE).and_then(|t| t.to_str().ok()).is_some_and(|t| t.starts_with(kind))
}

/// A product's picture. A drawing may carry script, so it runs none when opened by itself.
pub fn picture((kind, bytes): (&'static str, Vec<u8>)) -> Response {
    let alone = "sandbox; default-src 'none'; style-src 'unsafe-inline'";
    ([(header::CONTENT_TYPE, kind), (header::CACHE_CONTROL, "no-cache"), (header::CONTENT_SECURITY_POLICY, alone)], bytes).into_response()
}

/// A page that names an empty picture names the one asked for above.
async fn never_empty(res: Response) -> Response {
    if !is_a(&res, "text/html") || res.headers().contains_key(header::CONTENT_ENCODING) {
        return res;
    }
    let (mut parts, body) = res.into_parts();
    let Ok(bytes) = axum::body::to_bytes(body, 16 << 20).await else { return StatusCode::BAD_GATEWAY.into_response() };
    let Ok(html) = std::str::from_utf8(&bytes) else { return Response::from_parts(parts, bytes.into()) };
    let html = html.replace("href=\"data:,\"", "href=\"/favicon.ico\"").replace("href='data:,'", "href='/favicon.ico'");
    // A browser asks for a manifest without cookies, so without the pass, unless the page says so.
    let html = html.replace("rel=\"manifest\"", "rel=\"manifest\" crossorigin=\"use-credentials\"");
    parts.headers.remove(header::CONTENT_LENGTH);
    Response::from_parts(parts, html.into())
}

/// How a product was asked for: by what stands before `.localhost`, or by its port at the phone's host.
#[derive(Clone, Copy)]
pub enum Asked<'a> {
    /// With what says who the person let in: at this address only their browser gets through.
    Name(&'a str, &'a Access),
    Port(&'a str, u16),
}

/// A product knows only its address on this computer, so a request from the phone is put in those
/// words: `local` is that one, `public` the one asked for. False for what another page may not do.
fn as_on_computer(req: &mut Request, local: &str, public: &str) -> bool {
    let read = req.method() == Method::GET && !req.headers().contains_key(header::UPGRADE);
    let ours = req.headers().get(header::ORIGIN).is_some_and(|o| o.as_bytes() == public.as_bytes());
    let (Ok(host), Ok(origin)) = (HeaderValue::from_str(local), HeaderValue::from_str(&format!("http://{local}"))) else { return false };
    if ours {
        req.headers_mut().insert(header::ORIGIN, origin);
    }
    req.headers_mut().insert(header::HOST, host);
    read || ours
}

/// An answer that sends the browser to the product's address on this computer sends a phone to its own.
fn turned_back(res: &mut Response, local: &str, public: &str) {
    if let Some(at) = res.headers().get(header::LOCATION).and_then(|l| l.to_str().ok())
        && let Some(rest) = at.strip_prefix(&format!("http://{local}")).filter(|r| r.is_empty() || r.starts_with(['/', '?', '#']))
        && let Ok(to) = HeaderValue::from_str(&format!("{public}{rest}"))
    {
        res.headers_mut().insert(header::LOCATION, to);
    }
}

pub async fn forward(e: &Engine, asked: Asked<'_>, mut req: Request) -> Response {
    let nothing = || page(StatusCode::NOT_FOUND, "Nothing is here", "No product has this address.", false);
    let (found, phone) = match asked {
        Asked::Name(slug, _) => (e.store.product_by_slug(slug).await, None),
        Asked::Port(host, port) => (Ok(e.store.product_by_id(i64::from(port) - FIRST_PORT).await.ok()), Some(host)),
    };
    let p = match found {
        Ok(Some(p)) => p,
        Ok(None) => return nothing(),
        Err(why) => return page(StatusCode::INTERNAL_SERVER_ERROR, "mandalia has a problem", &format!("{why:#}"), true),
    };
    // For a link from one product's page to another: mandalia's to answer, never the product's.
    if let Some(short) = req.uri().path().strip_prefix("/_mandalia/open/") {
        return match e.store.product_by_slug(short).await {
            Ok(Some(to)) => Redirect::to(&format!("{}/", e.address_of(&to, phone))).into_response(),
            _ => nothing(),
        };
    }
    if let Some(own) = e.own_address(p.id) {
        return Redirect::temporary(&phone.map_or(own, |_| format!("{}/", e.address_of(&p, phone)))).into_response();
    }
    if let Asked::Name(slug, _) = asked
        && let Some(to) = e.moved_to(&p, slug, req.uri().path_and_query().map_or("/", |x| x.as_str()))
    {
        return Redirect::temporary(&to).into_response();
    }
    if let Asked::Name(_, access) = asked
        && let Some(answer) = entry::gate(access, e.config.port, &p, &mut req)
    {
        return answer;
    }
    // Who the person is on Tailscale is no product's business.
    let theirs: Vec<HeaderName> = req.headers().keys().filter(|k| k.as_str().starts_with("tailscale-")).cloned().collect();
    for name in theirs {
        req.headers_mut().remove(name);
    }
    let turned = phone.map(|_| (format!("{}.localhost:{}", p.slug, e.config.port), e.address_of(&p, phone)));
    if let Some((local, public)) = &turned
        && !as_on_computer(&mut req, local, public)
    {
        return (StatusCode::FORBIDDEN, "Another page tried to use this product.").into_response();
    }
    // What a browser asks for when a page names no picture. A product without one gets mandalia's.
    if req.uri().path() == "/favicon.ico" {
        let own = if p.run_state == RunState::Running { to_app(e, &p, req).await } else { None };
        return match own.filter(|r| r.status().is_success() && is_a(r, "image/")) {
            Some(own) => own,
            None => picture(e.icon(&p).await),
        };
    }
    match p.run_state {
        RunState::Running => {}
        RunState::Starting => return page(StatusCode::SERVICE_UNAVAILABLE, &p.name, "It is starting. This page opens it by itself.", true),
        RunState::New => return page(StatusCode::SERVICE_UNAVAILABLE, &p.name, "The first version is still being built.", true),
        RunState::Stopped => return page(StatusCode::SERVICE_UNAVAILABLE, &p.name, "It is stopped. Start it from mandalia.", false),
        RunState::Broken => return page(StatusCode::SERVICE_UNAVAILABLE, &p.name, "It keeps stopping. mandalia has made a ticket to repair it.", false),
    }
    // A page is read here, so it has to come unpacked.
    if req.headers().get(header::ACCEPT).and_then(|a| a.to_str().ok()).is_some_and(|a| a.contains("text/html")) {
        req.headers_mut().remove(header::ACCEPT_ENCODING);
    }
    let Some(res) = to_app(e, &p, req).await else {
        return page(StatusCode::BAD_GATEWAY, &p.name, "It does not answer just now. This page tries again by itself.", true);
    };
    let mut res = never_empty(res).await;
    if let Some((local, public)) = &turned {
        turned_back(&mut res, local, public);
    }
    // A product may not be put inside another site's page.
    res.headers_mut().entry(header::X_FRAME_OPTIONS).or_insert(HeaderValue::from_static("SAMEORIGIN"));
    res
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_page_with_an_empty_picture_names_mandalias() {
        let html = |kind: &str| ([(header::CONTENT_TYPE, kind.to_owned())], "<link rel=\"icon\" href=\"data:,\"><link rel=\"icon\" href=\"data:,x\">").into_response();
        for (kind, named) in [("text/html; charset=utf-8", "/favicon.ico"), ("text/plain", "data:,")] {
            let body = axum::body::to_bytes(never_empty(html(kind)).await.into_body(), usize::MAX).await.unwrap();
            assert_eq!(std::str::from_utf8(&body).unwrap(), format!("<link rel=\"icon\" href=\"{named}\"><link rel=\"icon\" href=\"data:,x\">"));
        }
    }

    #[tokio::test]
    async fn a_manifest_is_asked_for_with_the_pass() {
        let page = ([(header::CONTENT_TYPE, "text/html")], "<link rel=\"manifest\" href=\"/m.json\">").into_response();
        let body = axum::body::to_bytes(never_empty(page).await.into_body(), usize::MAX).await.unwrap();
        assert_eq!(&body[..], b"<link rel=\"manifest\" crossorigin=\"use-credentials\" href=\"/m.json\">");
    }

    #[tokio::test]
    async fn the_waiting_page_has_the_librarys_colors() {
        let res = page(StatusCode::SERVICE_UNAVAILABLE, "Books", "It is starting.", true);
        let body = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();
        let html = String::from_utf8(body.to_vec()).unwrap();
        assert!(html.contains("--ground:") && html.contains("background:var(--ground)"), "{html}");
        assert!(html.contains("color:var(--ink)") && html.contains("lamplight"), "{html}");
    }
}
