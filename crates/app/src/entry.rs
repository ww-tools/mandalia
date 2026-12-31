//! A product's address on this computer opens only for a browser the person let in to mandalia. Each
//! address has a pass of its own, a cookie, which mandalia's address hands out with a one-time code:
//! the session cookie is never sent to a product's address. A product reaches this computer's ports
//! from the same address as the browser, so where a request comes from says nothing.
use crate::access::{Access, same};
use crate::cli::enc;
use crate::proxy::{self, LIGHT};
use crate::server::{App, AtPhone};
use axum::extract::{Query, Request, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::response::{IntoResponse, Redirect, Response};
use axum::{Extension, body::Body};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use store::Product;

/// On a product's address: takes the code, and then sees that the browser kept the pass.
const DOOR: &str = "/_mandalia/pass";

#[derive(Deserialize, Default)]
struct Door {
    k: Option<String>,
    at: Option<String>,
}

/// Takes the pass out of what goes to the product, and says whether it was this product's.
fn take_pass(headers: &mut HeaderMap, name: &str, pass: &str) -> bool {
    let all: Vec<HeaderValue> = headers.get_all(header::COOKIE).iter().cloned().collect();
    if !all.iter().any(|v| v.as_bytes().windows(name.len()).any(|w| w == name.as_bytes())) {
        return false;
    }
    headers.remove(header::COOKIE);
    let mut held = false;
    for v in all {
        let theirs: Vec<&[u8]> = v
            .as_bytes()
            .split(|b| *b == b';')
            .filter(|c| {
                let value = c.trim_ascii().strip_prefix(name.as_bytes()).and_then(|r| r.strip_prefix(b"="));
                held |= value.is_some_and(|v| same(v, pass.as_bytes()));
                value.is_none()
            })
            .collect();
        if let Ok(kept) = HeaderValue::from_bytes(theirs.join(&b';').trim_ascii_start())
            && !kept.is_empty()
        {
            headers.append(header::COOKIE, kept);
        }
    }
    held
}

/// A page the person goes to, not something a page fetches.
fn is_visit(req: &Request<Body>) -> bool {
    let text = |n| req.headers().get(n).and_then(|v: &HeaderValue| v.to_str().ok());
    let page = text("sec-fetch-mode").map_or_else(|| text("accept").is_some_and(|a| a.contains("text/html")), |m| m == "navigate");
    req.method() == Method::GET && !req.headers().contains_key(header::UPGRADE) && page
}

/// What mandalia answers itself to a request for a product. None when it may go on to the product.
pub fn gate(access: &Access, port: u16, p: &Product, req: &mut Request) -> Option<Response> {
    // With the port: cookies ignore it, and another mandalia on this computer has passes of its own.
    let name = format!("mandalia_entry_{port}");
    let held = take_pass(req.headers_mut(), &name, &access.pass(p.id));
    let here = format!("http://{}.localhost:{port}", p.slug);
    if req.uri().path() != DOOR {
        if held {
            return None;
        }
        if !is_visit(req) {
            return Some((StatusCode::UNAUTHORIZED, "Reload this page to go on.").into_response());
        }
        let at = req.uri().path_and_query().map_or("/", |x| x.as_str());
        return Some(Redirect::to(&format!("http://localhost:{port}/pass?to={}&at={}", p.slug, enc(at))).into_response());
    }
    let q = Query::<Door>::try_from_uri(req.uri()).map(|q| q.0).unwrap_or_default();
    // Only ever a path of this product, whatever was asked.
    let at = q.at.filter(|a| a.starts_with('/')).unwrap_or_else(|| "/".into());
    Some(match q.k {
        Some(k) if access.use_code(&k, Some(p.id)) => {
            let mut res = Redirect::to(&format!("{here}{DOOR}?at={}", enc(&at))).into_response();
            if let Ok(v) = format!("{name}={}; HttpOnly; SameSite=Lax; Path=/; Max-Age=31536000", access.pass(p.id)).parse() {
                res.headers_mut().insert(header::SET_COOKIE, v);
            }
            res
        }
        // A used or old code: the page is asked for anew.
        Some(_) => Redirect::to(&format!("{here}{at}")).into_response(),
        None if held => Redirect::to(&format!("{here}{at}")).into_response(),
        // Ends here, or a browser that keeps no cookies would be sent back and forth.
        None => proxy::page(StatusCode::UNAUTHORIZED, &p.name, "Your browser did not keep what it needs to open this. Allow cookies for this address, then try again.", false),
    })
}

#[derive(Deserialize)]
pub struct To {
    to: String,
    #[serde(default)]
    at: String,
    again: Option<String>,
}

/// A page of this file at mandalia's own address, where the usual rules would stop its one script.
fn at_home(mut res: Response) -> Response {
    let script = LIGHT.trim_start_matches("<script>").trim_end_matches("</script>");
    let rules = format!("default-src 'none'; style-src 'unsafe-inline'; img-src 'self'; script-src 'sha256-{}'; frame-ancestors 'none'; base-uri 'none'", STANDARD.encode(Sha256::digest(script)));
    if let Ok(v) = rules.parse() {
        res.headers_mut().insert(header::CONTENT_SECURITY_POLICY, v);
    }
    res
}

/// `/pass` at mandalia's own address: with a session, on to the product's address with a code.
pub async fn ask(State(app): State<App>, phone: Option<Extension<AtPhone>>, headers: HeaderMap, Query(q): Query<To>) -> Response {
    // The phone has no passes: its login is checked on every request.
    if phone.is_some() {
        return Redirect::to("/").into_response();
    }
    let Ok(Some(p)) = app.engine.store.product_by_slug(&q.to).await else {
        return at_home(proxy::page(StatusCode::NOT_FOUND, "Nothing is here", "No product has this address.", false));
    };
    let port = app.engine.config.port;
    if app.access.who(&headers).is_some() {
        let code = app.access.new_code(Some(p.id));
        return Redirect::to(&format!("http://{}.localhost:{port}{DOOR}?k={code}&at={}", p.slug, enc(&q.at))).into_response();
    }
    // Coming from another site, a browser holds the session cookie back. It sends it when the person
    // goes on from here. A typed address has it at once.
    if q.again.is_some() || headers.get("sec-fetch-site").is_some_and(|s| s == "none") {
        return at_home(proxy::page(StatusCode::UNAUTHORIZED, "Open mandalia first", "Open mandalia from its shortcut, then try this page again.", false));
    }
    let on = format!("<p><a class=go href=\"/pass?to={}&amp;at={}&amp;again=1\">Open it</a></p>", enc(&q.to), enc(&q.at));
    let (parts, body) = proxy::page(StatusCode::OK, &p.name, "One more click opens it.", false).into_parts();
    let text = axum::body::to_bytes(body, 1 << 20).await.unwrap_or_default();
    at_home(Response::from_parts(parts, Body::from([&text[..], on.as_bytes()].concat())))
}
