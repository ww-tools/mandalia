//! Making outgoing HTTP calls. Used by the client, and by the server when it forwards.

use crate::error::WireError;
use crate::io::BoxIo;
use crate::types::{Headers, Method, Target};
use http_body_util::combinators::UnsyncBoxBody;
use http_body_util::{BodyExt, Full};
use hyper::body::{Bytes, Incoming};
use hyper::header::{HeaderMap, HeaderName, HeaderValue};
use hyper_util::client::legacy::Client as LegacyClient;
use hyper_util::client::legacy::connect::HttpConnector;
use hyper_util::rt::{TokioExecutor, TokioIo};
use rustls::pki_types::CertificateDer;
use rustls::{ClientConfig, RootCertStore};
use std::sync::Arc;
use std::time::Duration;
use tokio::time::timeout;

pub(crate) type BoxErr = Box<dyn std::error::Error + Send + Sync>;
pub(crate) type BodyBox = UnsyncBoxBody<Bytes, BoxErr>;
type Https = hyper_rustls::HttpsConnector<HttpConnector>;

/// Headers that belong to one connection and must not be passed on.
pub(crate) fn is_hop_header(name: &str) -> bool {
    const HOP: [&str; 9] = [
        "connection",
        "keep-alive",
        "proxy-authenticate",
        "proxy-authorization",
        "proxy-connection",
        "te",
        "trailer",
        "transfer-encoding",
        "upgrade",
    ];
    HOP.iter().any(|h| name.eq_ignore_ascii_case(h))
}

pub(crate) fn full_body(bytes: Vec<u8>) -> BodyBox {
    Full::new(Bytes::from(bytes))
        .map_err(|never| -> BoxErr { match never {} })
        .boxed_unsync()
}

pub(crate) fn headers_from(map: &HeaderMap) -> Headers {
    let mut out = Headers::new();
    for (name, value) in map {
        out.add(
            name.as_str(),
            String::from_utf8_lossy(value.as_bytes()).into_owned(),
        );
    }
    out
}

/// The whole chain of causes of an error, as one line.
pub(crate) fn chain(e: &(dyn std::error::Error + 'static)) -> String {
    let mut text = e.to_string();
    let mut next = e.source();
    while let Some(inner) = next {
        text.push_str(": ");
        text.push_str(&inner.to_string());
        next = inner.source();
    }
    text
}

/// The roots a client trusts: the bundled public roots, or (tests only) one given root.
pub(crate) fn tls_config(
    extra_root: Option<CertificateDer<'static>>,
) -> Result<ClientConfig, WireError> {
    let mut roots = RootCertStore::empty();
    match extra_root {
        Some(der) => roots.add(der).map_err(|e| WireError::Tls(e.to_string()))?,
        None => roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned()),
    }
    // The ring provider offers no post-quantum key exchange; that is accepted and the only way
    // to build it without the "aws-lc" provider the stack table does not carry.
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = ClientConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13, &rustls::version::TLS12])
        .map_err(|e| WireError::Tls(e.to_string()))?
        .with_root_certificates(roots)
        .with_no_client_auth();
    Ok(config)
}

/// Opens connections and sends one request on each.
pub(crate) struct Dialer {
    connect: Duration,
    https: LegacyClient<Https, BodyBox>,
}

impl Dialer {
    pub(crate) fn new(connect: Duration, tls: ClientConfig) -> Self {
        let mut http = HttpConnector::new();
        http.enforce_http(false);
        http.set_nodelay(true);
        http.set_connect_timeout(Some(connect));
        let connector = hyper_rustls::HttpsConnectorBuilder::new()
            .with_tls_config(tls)
            .https_or_http()
            .enable_http1()
            .wrap_connector(http);
        let https = LegacyClient::builder(TokioExecutor::new())
            .pool_max_idle_per_host(0)
            .build(connector);
        Self { connect, https }
    }

    /// Sends one request and returns the answer as soon as its head has arrived.
    pub(crate) async fn dispatch(
        &self,
        target: &Target,
        method: &Method,
        path: &str,
        headers: &Headers,
        body: Vec<u8>,
    ) -> Result<hyper::Response<Incoming>, WireError> {
        match target {
            Target::Https { host, port } => {
                let uri = format!("https://{}{}", authority(host, *port), origin_form(path));
                let req = build_request(method, &uri, headers, &authority(host, *port), body)?;
                self.https.request(req).await.map_err(|e| {
                    let text = chain(&e);
                    if e.is_connect() && looks_like_tls(&text) {
                        WireError::Tls(tls_words(&text))
                    } else if e.is_connect() {
                        WireError::Connect(text)
                    } else {
                        WireError::Remote(text)
                    }
                })
            }
            // The request is built first: a request that cannot be sent never opens a connection.
            Target::Http { host, port } => {
                let req = build_request(
                    method,
                    &origin_form(path),
                    headers,
                    &authority(host, *port),
                    body,
                )?;
                send_on(self.connect_plain(target).await?, req).await
            }
            #[cfg(unix)]
            Target::Unix(_) => {
                let req = build_request(method, &origin_form(path), headers, "localhost", body)?;
                send_on(self.connect_plain(target).await?, req).await
            }
            #[cfg(windows)]
            Target::Pipe(_) => {
                let req = build_request(method, &origin_form(path), headers, "localhost", body)?;
                send_on(self.connect_plain(target).await?, req).await
            }
        }
    }

    async fn connect_plain(&self, target: &Target) -> Result<BoxIo, WireError> {
        let step = async {
            match target {
                Target::Http { host, port } => {
                    let s = tokio::net::TcpStream::connect((host.as_str(), *port))
                        .await
                        .map_err(|e| WireError::Connect(format!("{host}:{port}: {e}")))?;
                    let _ = s.set_nodelay(true);
                    Ok::<BoxIo, WireError>(Box::new(s))
                }
                #[cfg(unix)]
                Target::Unix(path) => {
                    let s = tokio::net::UnixStream::connect(path)
                        .await
                        .map_err(|e| WireError::Connect(format!("{}: {e}", path.display())))?;
                    Ok::<BoxIo, WireError>(Box::new(s))
                }
                #[cfg(windows)]
                Target::Pipe(name) => open_pipe(name).await,
                Target::Https { .. } => Err(WireError::Internal(
                    "a secure target takes the other path".into(),
                )),
            }
        };
        match timeout(self.connect, step).await {
            Ok(r) => r,
            Err(_) => Err(WireError::Timeout("opening the connection")),
        }
    }
}

#[cfg(windows)]
async fn open_pipe(name: &str) -> Result<BoxIo, WireError> {
    use tokio::net::windows::named_pipe::ClientOptions;
    // The pipe may be busy for a moment while the server makes its next instance.
    const PIPE_BUSY: i32 = 231;
    loop {
        match ClientOptions::new().open(name) {
            Ok(p) => return Ok(Box::new(p)),
            Err(e) if e.raw_os_error() == Some(PIPE_BUSY) => {
                tokio::time::sleep(Duration::from_millis(20)).await
            }
            Err(e) => return Err(WireError::Connect(format!("{name}: {e}"))),
        }
    }
}

/// Says in plain words why a certificate was refused, then keeps the technical text for whoever helps.
fn tls_words(text: &str) -> String {
    let t = text.to_ascii_lowercase();
    let any = |keys: &[&str]| keys.iter().any(|k| t.contains(k));
    let plain = if any(&["notvalidforname", "not valid for name"]) {
        "the certificate belongs to a different website name than the one asked for"
    } else if any(&["unknownissuer", "unknown issuer"]) {
        "this computer does not trust who vouched for the website's certificate"
    } else if any(&["notvalidyet", "not valid yet", "not valid before"]) {
        "the website's certificate is not valid yet (is this computer's clock right?)"
    } else if any(&["expired"]) {
        "the website's certificate has run out of date"
    } else {
        "the website could not prove who it is"
    };
    format!("{plain} ({text})")
}

fn looks_like_tls(text: &str) -> bool {
    let t = text.to_ascii_lowercase();
    [
        "certificate",
        "tls",
        "handshake",
        "invalid peer",
        "unknownissuer",
        "notvalidforname",
        "rustls",
    ]
    .iter()
    .any(|k| t.contains(k))
}

fn authority(host: &str, port: u16) -> String {
    if host.contains(':') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    }
}

fn origin_form(path: &str) -> String {
    if path.starts_with('/') {
        path.to_string()
    } else {
        format!("/{path}")
    }
}

fn build_request(
    method: &Method,
    uri: &str,
    headers: &Headers,
    host: &str,
    body: Vec<u8>,
) -> Result<hyper::Request<BodyBox>, WireError> {
    let m = hyper::Method::from_bytes(method.as_str().as_bytes())
        .map_err(|e| WireError::Input(format!("method: {e}")))?;
    let mut builder = hyper::Request::builder().method(m).uri(uri);
    let mut has_host = false;
    for (name, value) in headers.iter() {
        if name.eq_ignore_ascii_case("content-length")
            || name.eq_ignore_ascii_case("transfer-encoding")
        {
            continue;
        }
        has_host |= name.eq_ignore_ascii_case("host");
        let n = HeaderName::from_bytes(name.as_bytes())
            .map_err(|e| WireError::Input(format!("header name {name}: {e}")))?;
        let v = HeaderValue::from_str(value).map_err(|_| {
            WireError::Input(format!("header {name} has a value that cannot be sent"))
        })?;
        builder = builder.header(n, v);
    }
    if !has_host {
        builder = builder.header(hyper::header::HOST, host);
    }
    builder
        .body(full_body(body))
        .map_err(|e| WireError::Input(e.to_string()))
}

async fn send_on(
    io: BoxIo,
    req: hyper::Request<BodyBox>,
) -> Result<hyper::Response<Incoming>, WireError> {
    let (mut sender, conn) = hyper::client::conn::http1::handshake(TokioIo::new(io))
        .await
        .map_err(|e| WireError::Remote(chain(&e)))?;
    tokio::spawn(async move {
        let _ = conn.with_upgrades().await;
    });
    sender
        .send_request(req)
        .await
        .map_err(|e| WireError::Remote(chain(&e)))
}

/// Reads a body to its end, refusing to keep more than `cap` bytes.
pub(crate) async fn read_capped(mut body: Incoming, cap: usize) -> Result<Vec<u8>, WireError> {
    let mut out = Vec::new();
    while let Some(frame) = body.frame().await {
        let frame = frame.map_err(|e| WireError::Remote(chain(&e)))?;
        if let Ok(data) = frame.into_data() {
            if out.len() + data.len() > cap {
                return Err(WireError::TooLarge(cap));
            }
            out.extend_from_slice(&data);
        }
    }
    Ok(out)
}
