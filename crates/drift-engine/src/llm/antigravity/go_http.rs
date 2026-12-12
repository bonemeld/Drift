//! HTTP/1.1 as Go's net/http sends it, for requests that must look like Antigravity's language server's: Host,
//! User-Agent, Content-Length, the other headers sorted, then `Accept-Encoding: gzip`, and nothing more. reqwest
//! always adds `Accept: */*` and orders headers its own way.

use std::collections::HashMap;
use std::io::Write;
use std::pin::Pin;
use std::sync::{Arc, Mutex, OnceLock};
use std::task::{Context, Poll};
use std::time::{Duration, Instant};

use bytes::Bytes;
use futures_util::Stream;
use http::{HeaderMap, Method, StatusCode};
use http_body_util::Full;
use hyper::body::Body as _;
use hyper::body::Incoming;
use hyper::client::conn::http1::{self, SendRequest};
use hyper_util::rt::TokioIo;
use rustls::crypto::aws_lc_rs::{cipher_suite as suite, default_provider, kx_group as group};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpStream;

use crate::llm::Error;

/// As long as reqwest's own connect limit.
const CONNECT: Duration = Duration::from_secs(15);
/// The most of a proxy's answer to CONNECT that is read.
const PROXY_HEAD: usize = 8 * 1024;

type Sender = SendRequest<Full<Bytes>>;
/// A connection kept idle, and since when.
type Kept = (Instant, Sender);
trait Io: AsyncRead + AsyncWrite + Send + Unpin {}
impl<T: AsyncRead + AsyncWrite + Send + Unpin> Io for T {}

/// A request as Go writes it.
pub(super) struct Outgoing<'a> {
    pub method: Method,
    pub url: &'a str,
    pub agent: &'a str,
    /// Every header but Host, User-Agent, Content-Length and Accept-Encoding, named as Go names them.
    pub headers: Vec<(&'static str, String)>,
    pub body: Option<Vec<u8>>,
}

/// Connections kept open between requests, one host's at a time, as Go's transport keeps them.
#[derive(Clone, Default)]
pub(super) struct Client {
    idle: Arc<Mutex<HashMap<String, Vec<Kept>>>>,
}

/// An idle connection is closed after this long, as Go's default transport closes one (`IdleConnTimeout`).
const IDLE: Duration = Duration::from_secs(90);

pub(super) struct Response {
    pub status: StatusCode,
    pub headers: HeaderMap,
    pub body: Body,
}

impl Client {
    pub(super) async fn send(&self, request: Outgoing<'_>) -> Result<Response, Error> {
        let url = reqwest::Url::parse(request.url).map_err(|error| Error::Transport(error.to_string()))?;
        let key = url.origin().ascii_serialization();
        // A kept connection the server has closed fails before it sends anything; Go's transport then sends the
        // request again on a new connection, once.
        let reused = match self.reuse(&key) {
            Some(mut sender) => match sender.ready().await {
                Ok(()) => sender
                    .send_request(written(&url, &request)?)
                    .await
                    .ok()
                    .map(|response| (sender, response)),
                Err(_) => None,
            },
            None => None,
        };
        let (sender, response) = match reused {
            Some(sent) => sent,
            None => {
                let mut sender = connect(&url).await?;
                sender.ready().await.map_err(transport)?;
                let response = sender.send_request(written(&url, &request)?).await.map_err(transport)?;
                (sender, response)
            }
        };
        let (parts, incoming) = response.into_parts();
        let gzip = parts
            .headers
            .get(http::header::CONTENT_ENCODING)
            .is_some_and(|encoding| encoding == "gzip");

        Ok(Response {
            status: parts.status,
            headers: parts.headers,
            body: Body {
                incoming,
                gunzip: gzip.then(|| flate2::write::GzDecoder::new(Vec::new())),
                back: Some((self.clone(), key, sender)),
            },
        })
    }

    fn reuse(&self, key: &str) -> Option<Sender> {
        let mut idle = self.idle.lock().unwrap();
        let senders = idle.get_mut(key)?;
        while let Some((since, sender)) = senders.pop() {
            if !sender.is_closed() && since.elapsed() < IDLE {
                return Some(sender);
            }
        }

        None
    }

    fn keep(&self, key: String, sender: Sender) {
        if !sender.is_closed() {
            self.idle
                .lock()
                .unwrap()
                .entry(key)
                .or_default()
                .push((Instant::now(), sender));
        }
    }
}

/// The request with its headers in the order Go writes them.
fn written(url: &reqwest::Url, request: &Outgoing<'_>) -> Result<http::Request<Full<Bytes>>, Error> {
    let host = match url.port() {
        Some(port) => format!("{}:{port}", url.host_str().unwrap_or_default()),
        None => url.host_str().unwrap_or_default().to_string(),
    };
    let path = match url.query() {
        Some(query) => format!("{}?{query}", url.path()),
        None => url.path().to_string(),
    };
    let mut builder = http::Request::builder()
        .method(request.method.clone())
        .uri(path)
        .header("Host", host)
        .header("User-Agent", request.agent);
    if let Some(body) = &request.body {
        builder = builder.header("Content-Length", body.len());
    }
    let mut headers = request.headers.clone();
    headers.sort_by(|a, b| a.0.cmp(b.0));
    for (name, value) in headers {
        builder = builder.header(name, value);
    }
    let body = Full::new(Bytes::from(request.body.clone().unwrap_or_default()));

    builder
        .header("Accept-Encoding", "gzip")
        .body(body)
        .map_err(|error| Error::Transport(error.to_string()))
}

/// A new connection: through `HTTPS_PROXY` when it names one, as Go's transport does, then TLS offering only HTTP/1.1.
async fn connect(url: &reqwest::Url) -> Result<Sender, Error> {
    let host = url.host_str().unwrap_or_default().to_string();
    let port = url.port_or_known_default().unwrap_or(443);
    let tls = url.scheme() == "https";
    let proxy = tls.then(proxy).flatten();
    let tcp = tokio::time::timeout(CONNECT, async {
        match &proxy {
            Some(proxy) => tunnel(proxy, &host, port).await,
            None => TcpStream::connect((host.as_str(), port)).await,
        }
    })
    .await
    .map_err(|_| Error::Transport(format!("could not connect to {host} within {} s", CONNECT.as_secs())))?
    .map_err(transport)?;

    let io: Box<dyn Io> = if tls {
        let name = rustls::pki_types::ServerName::try_from(host.clone()).map_err(transport)?;
        Box::new(
            tokio_rustls::TlsConnector::from(tls_config()?)
                .connect(name, tcp)
                .await
                .map_err(transport)?,
        )
    } else {
        Box::new(tcp)
    };
    let (sender, connection) = http1::Builder::new()
        .title_case_headers(true)
        .handshake(TokioIo::new(io))
        .await
        .map_err(transport)?;
    tokio::spawn(connection);

    Ok(sender)
}

/// TLS as close to Go's as rustls goes: Go's suites and groups in Go's order (its CBC suites and P-521 are not in
/// rustls), its signature algorithms in its order, no session tickets or PSK modes, which Go's client sends without a
/// session cache. rustls still shuffles its extensions and cannot send renegotiation_info or SCT requests.
fn tls_config() -> Result<Arc<rustls::ClientConfig>, Error> {
    static CONFIG: OnceLock<Arc<rustls::ClientConfig>> = OnceLock::new();
    if let Some(config) = CONFIG.get() {
        return Ok(config.clone());
    }
    let provider = Arc::new(rustls::crypto::CryptoProvider {
        cipher_suites: vec![
            suite::TLS_ECDHE_ECDSA_WITH_AES_128_GCM_SHA256,
            suite::TLS_ECDHE_RSA_WITH_AES_128_GCM_SHA256,
            suite::TLS_ECDHE_ECDSA_WITH_AES_256_GCM_SHA384,
            suite::TLS_ECDHE_RSA_WITH_AES_256_GCM_SHA384,
            suite::TLS_ECDHE_ECDSA_WITH_CHACHA20_POLY1305_SHA256,
            suite::TLS_ECDHE_RSA_WITH_CHACHA20_POLY1305_SHA256,
            suite::TLS13_AES_128_GCM_SHA256,
            suite::TLS13_AES_256_GCM_SHA384,
            suite::TLS13_CHACHA20_POLY1305_SHA256,
        ],
        kx_groups: vec![
            group::X25519MLKEM768,
            group::SECP256R1MLKEM768,
            group::SECP384R1,
            group::X25519,
            group::SECP256R1,
        ],
        ..default_provider()
    });
    let platform = rustls_platform_verifier::Verifier::new(provider.clone()).map_err(transport)?;
    let mut config = rustls::ClientConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13, &rustls::version::TLS12])
        .map_err(transport)?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(GoOrder(platform)))
        .with_no_client_auth();
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    config.resumption = rustls::client::Resumption::disabled();

    Ok(CONFIG.get_or_init(|| Arc::new(config)).clone())
}

/// The signature algorithms Go offers, in its order (its ML-DSA ones aside, which rustls cannot verify).
const GO_SCHEMES: [rustls::SignatureScheme; 10] = {
    use rustls::SignatureScheme as Scheme;
    [
        Scheme::RSA_PSS_SHA256,
        Scheme::ECDSA_NISTP256_SHA256,
        Scheme::ED25519,
        Scheme::RSA_PSS_SHA384,
        Scheme::RSA_PSS_SHA512,
        Scheme::RSA_PKCS1_SHA256,
        Scheme::RSA_PKCS1_SHA384,
        Scheme::RSA_PKCS1_SHA512,
        Scheme::ECDSA_NISTP384_SHA384,
        Scheme::ECDSA_NISTP521_SHA512,
    ]
};

/// The platform's certificate checks, offering their signature algorithms in Go's order.
#[derive(Debug)]
struct GoOrder(rustls_platform_verifier::Verifier);

impl rustls::client::danger::ServerCertVerifier for GoOrder {
    fn verify_server_cert(
        &self,
        end_entity: &rustls::pki_types::CertificateDer<'_>,
        intermediates: &[rustls::pki_types::CertificateDer<'_>],
        server_name: &rustls::pki_types::ServerName<'_>,
        ocsp: &[u8],
        now: rustls::pki_types::UnixTime,
    ) -> Result<rustls::client::danger::ServerCertVerified, rustls::Error> {
        self.0
            .verify_server_cert(end_entity, intermediates, server_name, ocsp, now)
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &rustls::pki_types::CertificateDer<'_>,
        signature: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        self.0.verify_tls12_signature(message, cert, signature)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &rustls::pki_types::CertificateDer<'_>,
        signature: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        self.0.verify_tls13_signature(message, cert, signature)
    }

    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        let supported = self.0.supported_verify_schemes();
        GO_SCHEMES
            .into_iter()
            .filter(|scheme| supported.contains(scheme))
            .collect()
    }
}

/// The proxy `HTTPS_PROXY` names, as `host:port`; only plain HTTP proxies, as Antigravity's own capture used.
fn proxy() -> Option<(String, u16)> {
    let named = ["HTTPS_PROXY", "https_proxy"]
        .into_iter()
        .find_map(|name| std::env::var(name).ok())?;
    let url = reqwest::Url::parse(&named).ok()?;
    Some((url.host_str()?.to_string(), url.port_or_known_default()?))
}

/// A TCP stream to `host:port` through the proxy's CONNECT.
async fn tunnel(proxy: &(String, u16), host: &str, port: u16) -> std::io::Result<TcpStream> {
    let mut stream = TcpStream::connect((proxy.0.as_str(), proxy.1)).await?;
    let ask =
        format!("CONNECT {host}:{port} HTTP/1.1\r\nHost: {host}:{port}\r\nUser-Agent: Go-http-client/1.1\r\n\r\n");
    stream.write_all(ask.as_bytes()).await?;

    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        if head.len() >= PROXY_HEAD || stream.read_u8().await.map(|byte| head.push(byte)).is_err() {
            return Err(std::io::Error::other("the proxy closed the tunnel"));
        }
    }
    let status = String::from_utf8_lossy(&head);
    if status.split_whitespace().nth(1).is_none_or(|code| code != "200") {
        return Err(std::io::Error::other(format!(
            "the proxy refused the tunnel: {}",
            status.lines().next().unwrap_or_default()
        )));
    }

    Ok(stream)
}

fn transport(error: impl std::fmt::Display) -> Error {
    Error::Transport(error.to_string())
}

/// A response's body, gunzipped when Google gzipped it; its connection is kept once the body ends.
pub(super) struct Body {
    incoming: Incoming,
    gunzip: Option<flate2::write::GzDecoder<Vec<u8>>>,
    back: Option<(Client, String, Sender)>,
}

impl Body {
    fn decoded(&mut self, data: Bytes) -> std::io::Result<Bytes> {
        let Some(gunzip) = &mut self.gunzip else {
            return Ok(data);
        };
        gunzip.write_all(&data)?;

        Ok(Bytes::from(std::mem::take(gunzip.get_mut())))
    }

    fn ended(&mut self) -> std::io::Result<Option<Bytes>> {
        if let Some((client, key, sender)) = self.back.take() {
            client.keep(key, sender);
        }
        let Some(mut gunzip) = self.gunzip.take() else {
            return Ok(None);
        };
        gunzip.try_finish()?;
        let rest = std::mem::take(gunzip.get_mut());

        Ok((!rest.is_empty()).then(|| Bytes::from(rest)))
    }
}

impl Stream for Body {
    type Item = std::io::Result<Bytes>;

    fn poll_next(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        loop {
            let frame = match Pin::new(&mut self.incoming).poll_frame(context) {
                Poll::Pending => return Poll::Pending,
                Poll::Ready(None) => return Poll::Ready(self.ended().transpose()),
                Poll::Ready(Some(Err(error))) => return Poll::Ready(Some(Err(std::io::Error::other(error)))),
                Poll::Ready(Some(Ok(frame))) => frame,
            };
            let Ok(data) = frame.into_data() else {
                continue;
            };
            match self.decoded(data) {
                Ok(bytes) if bytes.is_empty() => {}
                other => return Poll::Ready(Some(other)),
            }
        }
    }
}

impl Response {
    /// The body, up to `limit` bytes, or None when it is longer or breaks off.
    pub(super) async fn bytes(self, limit: usize) -> Option<Vec<u8>> {
        use futures_util::StreamExt;

        let mut body = Vec::new();
        let mut stream = self.body;
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.ok()?;
            if body.len() + chunk.len() > limit {
                return None;
            }
            body.extend_from_slice(&chunk);
        }

        Some(body)
    }
}
