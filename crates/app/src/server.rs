//! Hosts, sessions, pages and the live stream.
use crate::access::{Access, COOKIE};
use crate::{api, proxy};
use anyhow::Result;
use axum::extract::{ConnectInfo, Query, Request, State};
use axum::http::{HeaderValue, Method, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use engine::Engine;
use futures_util::{Stream, StreamExt};
use serde::Deserialize;
use serde_json::json;
use std::convert::Infallible;
use std::net::SocketAddr;
use std::sync::Arc;
use tokio_stream::wrappers::BroadcastStream;
use tower_http::services::{ServeDir, ServeFile};

#[derive(Clone)]
pub struct App {
    pub engine: Arc<Engine>,
    pub access: Arc<Access>,
}

pub async fn serve(engine: Arc<Engine>, access: Access) -> Result<()> {
    let pages = std::env::var("MANDALIA_PAGES").unwrap_or_else(|_| "/opt/mandalia/web".into());
    let app = App { engine, access: Arc::new(access) };
    let api = api::routes()
        .route("/stream", get(stream))
        .route("/links", post(new_link))
        .fallback(|| async { (StatusCode::NOT_FOUND, Json(json!({ "code": "not_found", "message": "There is nothing at this address.", "fix": "" }))) })
        .layer(middleware::from_fn_with_state(app.clone(), guard));
    let router = Router::new()
        .route("/health", get(health))
        .route("/enter", get(enter))
        .nest("/api/v1", api)
        .fallback_service(ServeDir::new(&pages).fallback(ServeFile::new(format!("{pages}/index.html"))))
        .layer(middleware::from_fn_with_state(app.clone(), by_host))
        .with_state(app);
    let l = tokio::net::TcpListener::bind(("0.0.0.0", 7700)).await?;
    axum::serve(l, router.into_make_service_with_connect_info::<SocketAddr>()).await?;
    Ok(())
}

/// The host decides: a product, mandalia itself, or nobody.
async fn by_host(State(app): State<App>, ConnectInfo(from): ConnectInfo<SocketAddr>, req: Request, next: Next) -> Response {
    let host = req.headers().get(header::HOST).and_then(|h| h.to_str().ok()).unwrap_or("").to_lowercase();
    let name = host.split(':').next().unwrap_or("");
    if let Some(slug) = name.strip_suffix(".localhost").filter(|s| !s.is_empty() && !s.contains('.')) {
        // A product reaches only those it uses, and not by the person's way in.
        return match app.engine.is_a_product(from.ip()).await {
            Ok(false) => proxy::forward(&app.engine, slug, req).await,
            Ok(true) => (StatusCode::FORBIDDEN, "A product cannot open another product here.").into_response(),
            Err(why) => {
                eprintln!("who asks for {slug}: {why:#}");
                (StatusCode::SERVICE_UNAVAILABLE, "mandalia cannot open this just now.").into_response()
            }
        };
    }
    if name != "localhost" && name != "127.0.0.1" {
        return (StatusCode::MISDIRECTED_REQUEST, "mandalia answers only at http://localhost").into_response();
    }
    let mut res = next.run(req).await;
    let h = res.headers_mut();
    h.entry(header::CONTENT_SECURITY_POLICY).or_insert(HeaderValue::from_static(
        "default-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; font-src 'self' data:; frame-ancestors 'none'; base-uri 'none'; form-action 'self'",
    ));
    h.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    h.insert(header::REFERRER_POLICY, HeaderValue::from_static("no-referrer"));
    res
}

async fn guard(State(app): State<App>, req: Request, next: Next) -> Response {
    if !app.access.own_page(req.headers(), req.method(), app.engine.config.port) {
        return (StatusCode::FORBIDDEN, Json(json!({ "code": "foreign_page", "message": "Another page tried to use mandalia.", "fix": "" }))).into_response();
    }
    if app.access.who(req.headers()).is_none() {
        return (StatusCode::UNAUTHORIZED, Json(json!({ "code": "no_session", "message": "Open mandalia from its shortcut, or run `mandalia open`.", "fix": "" }))).into_response();
    }
    let key = req.headers().get("idempotency-key").and_then(|k| k.to_str().ok()).filter(|_| req.method() != Method::GET).map(|k| format!("{} {k}", req.uri().path()));
    let Some(key) = key else { return next.run(req).await };
    if let Ok(Some((status, body))) = app.engine.store.remembered(&key).await {
        return (StatusCode::from_u16(status as u16).unwrap_or(StatusCode::OK), Json(body)).into_response();
    }
    let res = next.run(req).await;
    if !res.status().is_success() {
        return res;
    }
    let (parts, body) = res.into_parts();
    let Ok(bytes) = axum::body::to_bytes(body, 4_000_000).await else { return StatusCode::INTERNAL_SERVER_ERROR.into_response() };
    if let Ok(v) = serde_json::from_slice(&bytes) {
        let _ = app.engine.store.remember(&key, i32::from(parts.status.as_u16()), &v).await;
    }
    Response::from_parts(parts, bytes.into())
}

async fn health(State(app): State<App>) -> Response {
    match app.engine.store.last_event().await {
        Ok(_) => Json(json!({ "ok": true, "version": env!("CARGO_PKG_VERSION") })).into_response(),
        Err(_) => StatusCode::SERVICE_UNAVAILABLE.into_response(),
    }
}

async fn new_link(State(app): State<App>) -> Json<serde_json::Value> {
    Json(json!({ "link": format!("http://localhost:{}/enter?k={}", app.engine.config.port, app.access.new_link()) }))
}

#[derive(Deserialize)]
struct Key {
    k: String,
}

async fn enter(State(app): State<App>, Query(q): Query<Key>) -> Response {
    let mut res = Redirect::to("/").into_response();
    if app.access.use_link(&q.k)
        && let Ok(v) = format!("{COOKIE}={}; HttpOnly; SameSite=Strict; Path=/; Max-Age=31536000", app.access.session()).parse()
    {
        res.headers_mut().insert(header::SET_COOKIE, v);
    }
    res
}

async fn stream(State(app): State<App>) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
    let notes = BroadcastStream::new(app.engine.notes.subscribe()).map(|n| {
        // One that fell behind is told to look at everything again.
        let text = n.ok().and_then(|n| serde_json::to_string(&n).ok()).unwrap_or_else(|| r#"{"topic":"state","product":null,"id":null}"#.into());
        Ok(Event::default().data(text))
    });
    Sse::new(notes).keep_alive(KeepAlive::default())
}
