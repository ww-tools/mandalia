//! Requests from a product to the ones it uses, each of those on a port of its own. What comes
//! back goes on piece by piece, so a stream that stays open works.
use crate::proxy;
use axum::extract::{ConnectInfo, Request};
use axum::http::{HeaderValue, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use axum::{Json, Router};
use engine::{Closed, Engine, Way};
use serde_json::json;
use std::collections::HashSet;
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use tokio::net::TcpListener;

fn refused(c: Closed) -> Response {
    let status = StatusCode::from_u16(c.status).unwrap_or(StatusCode::BAD_GATEWAY);
    (status, Json(json!({ "code": c.code, "message": c.message, "fix": "" }))).into_response()
}

/// `way` says for the address of the one who asks where the request goes.
fn router<F, Fut>(way: F) -> Router
where
    F: Fn(IpAddr) -> Fut + Clone + Send + Sync + 'static,
    Fut: Future<Output = Result<Way, Closed>> + Send,
{
    Router::new().fallback(move |ConnectInfo(from): ConnectInfo<SocketAddr>, mut req: Request| {
        let way = way.clone();
        async move {
            let way = match way(from.ip()).await {
                Ok(w) => w,
                Err(why) => return refused(why),
            };
            // Only the path is the asker's; where it goes is not.
            let to = format!("http://{}{}", way.to, req.uri().path_and_query().map_or("/", |x| x.as_str()));
            let (Ok(uri), Ok(host)) = (to.parse::<Uri>(), HeaderValue::from_str(&way.host)) else { return StatusCode::BAD_REQUEST.into_response() };
            *req.uri_mut() = uri;
            req.headers_mut().insert(header::HOST, host);
            match proxy::send(req).await {
                Some(res) => res,
                None => refused(Closed { status: 502, code: "used_silent", message: "The product this one uses does not answer just now.".into() }),
            }
        }
    })
}

async fn serve(l: TcpListener, app: Router) {
    if let Err(why) = axum::serve(l, app.into_make_service_with_connect_info::<SocketAddr>()).await {
        eprintln!("a used product's address stopped: {why:#}");
    }
}

/// Opens each port as soon as a product is told of it, for as long as the engine runs.
pub async fn run(engine: Arc<Engine>) {
    let mut ways = engine.ways();
    let mut open = HashSet::new();
    loop {
        let wanted: Vec<u16> = ways.borrow_and_update().iter().copied().filter(|p| !open.contains(p)).collect();
        for port in wanted {
            let l = match TcpListener::bind(("0.0.0.0", port)).await {
                Ok(l) => l,
                Err(why) => {
                    eprintln!("the address on port {port} could not be opened: {why}");
                    continue;
                }
            };
            let (e, target) = (engine.clone(), Engine::way_of(port));
            tokio::spawn(serve(
                l,
                router(move |from| {
                    let e = e.clone();
                    async move { e.way(from, target).await }
                }),
            ));
            open.insert(port);
        }
        if ways.changed().await.is_err() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpStream;
    use tokio::sync::oneshot;

    /// Reads until `end` has arrived, or gives up after five seconds.
    async fn until(c: &mut TcpStream, end: &str) -> String {
        let mut got = String::new();
        let mut b = [0u8; 1024];
        let read = async {
            while !got.contains(end) {
                let n = c.read(&mut b).await.unwrap();
                assert!(n > 0, "closed after: {got}");
                got.push_str(&String::from_utf8_lossy(&b[..n]));
            }
        };
        let arrived = tokio::time::timeout(Duration::from_secs(5), read).await.is_ok();
        assert!(arrived, "{end} did not arrive, only: {got}");
        got
    }

    #[tokio::test]
    async fn a_stream_is_passed_on_as_it_comes() {
        let used = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let front = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let (to, at) = (used.local_addr().unwrap().to_string(), front.local_addr().unwrap());
        tokio::spawn(serve(
            front,
            router(move |_| {
                let to = to.clone();
                async move { Ok(Way { to, host: "nashor.localhost:7700".into() }) }
            }),
        ));
        let (go_on, wait) = oneshot::channel();
        let product = tokio::spawn(async move {
            let (mut c, _) = used.accept().await.unwrap();
            let asked = until(&mut c, "\r\n\r\n").await;
            c.write_all(b"HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ntransfer-encoding: chunked\r\n\r\nb\r\ndata: one\n\n\r\n").await.unwrap();
            // The second piece is only sent once the first is at the other end.
            wait.await.unwrap();
            c.write_all(b"b\r\ndata: two\n\n\r\n0\r\n\r\n").await.unwrap();
            asked
        });
        let mut asker = TcpStream::connect(at).await.unwrap();
        asker.write_all(b"GET /moves?game=1 HTTP/1.1\r\nHost: engine:20003\r\n\r\n").await.unwrap();
        assert!(!until(&mut asker, "data: one").await.contains("data: two"));
        go_on.send(()).unwrap();
        until(&mut asker, "data: two").await;
        let asked = product.await.unwrap().to_lowercase();
        assert!(asked.starts_with("get /moves?game=1 ") && asked.contains("host: nashor.localhost:7700\r\n"), "{asked}");
    }

    #[tokio::test]
    async fn a_closed_way_answers_at_once_and_says_why() {
        let front = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = front.local_addr().unwrap();
        tokio::spawn(serve(front, router(|_| async { Err(Closed { status: 503, code: "used_stopped", message: "Nashor is stopped.".into() }) })));
        let mut asker = TcpStream::connect(at).await.unwrap();
        asker.write_all(b"GET / HTTP/1.1\r\nHost: engine:20003\r\n\r\n").await.unwrap();
        let said = until(&mut asker, "Nashor is stopped.").await;
        assert!(said.starts_with("HTTP/1.1 503") && said.contains("used_stopped"), "{said}");
    }
}
