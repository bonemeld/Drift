use crate::{RemoteAccess, auth};
use axum::Router;
use axum::body::Body;
use axum::extract::{ConnectInfo, DefaultBodyLimit, Extension, Request, State};
use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode, Uri, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::{any, get, post};
use futures_util::StreamExt;
use std::path::{Component, Path};
use std::sync::Arc;
use tokio::sync::watch;
use tower::ServiceExt;

use super::tunnel::TunnelHost;

/// Maximum engine request size, including attachments carried in prompts.
const MAX_ENGINE_BODY: usize = drift_engine::api::MAX_REQUEST_BYTES;
/// What the gateway reads itself is a few short fields.
const MAX_BODY: usize = 64 * 1024;

pub(super) fn router(access: Arc<RemoteAccess>) -> Router {
    Router::new()
        .route("/", get(|| async { Redirect::temporary("/companion") }))
        .route("/companion", get(static_asset))
        .route("/auth/options", get(auth::options))
        .route("/auth/certificate", get(auth::certificate))
        .route("/auth/login", post(auth::login))
        .route("/auth/request", post(auth::request_open))
        .route("/auth/request/reveal", post(auth::request_reveal))
        .route("/auth/request/wait", post(auth::request_wait))
        .route("/auth/request/cancel", post(auth::request_cancel))
        .route("/auth/logout", post(auth::logout))
        .route("/auth/me", get(auth::me))
        // A wildcard route would leak its path parameter into the engine's own extractors.
        .nest_service(
            "/engine",
            any(native_engine)
                .layer(DefaultBodyLimit::max(MAX_ENGINE_BODY))
                .with_state(access.clone()),
        )
        .fallback(static_asset)
        .layer(DefaultBodyLimit::max(MAX_BODY))
        .layer(middleware::from_fn_with_state(access.clone(), gateway_middleware))
        .layer(middleware::from_fn(host_guard))
        .with_state(access)
}

async fn gateway_middleware(State(access): State<Arc<RemoteAccess>>, mut request: Request, next: Next) -> Response {
    let path = request.uri().path().to_string();
    let enabled = access.enabled();
    let response = if enabled && auth::browser_path(&path) && !access.browser_enabled() {
        (StatusCode::NOT_FOUND, "Browser access is turned off in Drift.").into_response()
    } else if auth::request_path(&path) && !from_this_network(&request) {
        let refusal = "Connect from the same network the first time. After that this device reaches it from anywhere.";
        (
            StatusCode::FORBIDDEN,
            axum::Json(serde_json::json!({ "error": refusal })),
        )
            .into_response()
    } else if enabled && auth::public_path(&path) {
        next.run(request).await
    } else if let Some((changes, device)) = access.authorize(request.headers()) {
        request.extensions_mut().insert(changes);
        request.extensions_mut().insert(device);
        next.run(request).await
    } else if enabled && request.method() == axum::http::Method::GET && auth::sign_in_path(&path) {
        auth::sign_in_page()
    } else {
        (StatusCode::UNAUTHORIZED, "remote access authentication required").into_response()
    };

    secure(response)
}

/// A first link comes from this computer's own networks: never through the tunnel, whose visitors are anyone.
fn from_this_network(request: &Request) -> bool {
    let peer = request.extensions().get::<ConnectInfo<std::net::SocketAddr>>();
    request.extensions().get::<TunnelHost>().is_none()
        && peer.is_some_and(|ConnectInfo(peer)| drift_pairing::on_local_network(peer.ip()))
}

/// Checks host and origin before authentication so DNS-rebound pages cannot reach even sign-in routes. A request
/// through the tunnel must also name the tunnel's own host: its visitor chose every header.
pub(super) async fn host_guard(request: Request, next: Next) -> Response {
    let authority = request.uri().authority().map(|authority| authority.as_str().to_owned());
    let tunnel = request.extensions().get::<TunnelHost>().map(|host| host.0.as_str());
    if valid_host_origin(request.headers(), authority.as_deref())
        && tunnel.is_none_or(|expected| names_host(request.headers(), authority.as_deref(), expected))
    {
        return next.run(request).await;
    }

    secure((StatusCode::FORBIDDEN, "invalid host or origin").into_response())
}

/// Validates matching HTTPS host and origin, including HTTP/2 authority from the URI rather than Host.
pub(super) fn valid_host_origin(headers: &HeaderMap, authority: Option<&str>) -> bool {
    let header_host = headers.get(header::HOST).and_then(|value| value.to_str().ok());
    let Some(host) = authority.or(header_host) else {
        return false;
    };
    if host.is_empty() || host.contains(['/', '\\', '@']) {
        return false;
    }

    let Some(origin) = headers.get(header::ORIGIN).and_then(|value| value.to_str().ok()) else {
        return true;
    };
    let Ok(origin) = url::Url::parse(origin) else {
        return false;
    };

    origin.scheme() == "https" && origin[url::Position::BeforeHost..url::Position::AfterPort] == *host
}

/// Whether the request's host is `expected`, with or without the HTTPS port every tunnel visitor connects on.
pub(super) fn names_host(headers: &HeaderMap, authority: Option<&str>, expected: &str) -> bool {
    let header_host = headers.get(header::HOST).and_then(|value| value.to_str().ok());
    let Some(host) = authority.or(header_host) else {
        return false;
    };

    let host = host.strip_suffix(":443").unwrap_or(host);
    host.eq_ignore_ascii_case(expected)
}

fn secure(mut response: Response) -> Response {
    let headers = response.headers_mut();
    headers.insert(header::REFERRER_POLICY, HeaderValue::from_static("no-referrer"));
    headers.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    headers.insert(
        HeaderName::from_static("content-security-policy"),
        HeaderValue::from_static("frame-ancestors 'self'"),
    );
    headers.insert(
        HeaderName::from_static("permissions-policy"),
        HeaderValue::from_static("camera=(), geolocation=()"),
    );
    headers
        .entry(header::CACHE_CONTROL)
        .or_insert(HeaderValue::from_static("no-store"));

    response
}

async fn static_asset(State(access): State<Arc<RemoteAccess>>, uri: Uri) -> Response {
    let Some(path) = static_path(uri.path()) else {
        return (StatusCode::BAD_REQUEST, "invalid asset path").into_response();
    };
    let path = if path.is_empty() || path == "companion" {
        "index.html"
    } else {
        path
    };
    let content = (access.assets)(path).or_else(|| {
        if Path::new(path).extension().is_none() {
            (access.assets)("index.html")
        } else {
            None
        }
    });
    // One kept packed goes as it is: every browser unpacks it, as it asks over HTTPS.
    let packed = || (access.assets)(&format!("{path}.br")).map(|content| (content, true));
    let Some((content, packed)) = content.map(|content| (content, false)).or_else(packed) else {
        return StatusCode::NOT_FOUND.into_response();
    };

    let mime = mime_guess::from_path(path).first_or_octet_stream();
    let mut response = Body::from(content).into_response();
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_str(mime.as_ref()).unwrap());
    if packed {
        headers.insert(header::CONTENT_ENCODING, HeaderValue::from_static("br"));
    }
    // Named by what is in them, so one never changes.
    if path.starts_with("assets/") {
        let kept = HeaderValue::from_static("private, max-age=31536000, immutable");
        headers.insert(header::CACHE_CONTROL, kept);
    }

    response
}

pub(super) fn static_path(path: &str) -> Option<&str> {
    let raw = path.trim_start_matches('/');
    let lower = raw.to_ascii_lowercase();
    if raw.contains('\\') || lower.contains("%2e") || lower.contains("%2f") || lower.contains("%5c") {
        return None;
    }
    if Path::new(raw)
        .components()
        .any(|part| !matches!(part, Component::Normal(_)))
        && !raw.is_empty()
    {
        return None;
    }

    Some(raw)
}

/// Serves the native engine under /engine after the gateway strips the mount prefix and authenticates the device.
/// Adds the engine token inside the gateway only; remote devices never receive it.
/// Leases sockets to device credentials so signing out closes them, and marks every request as remote.
async fn native_engine(
    State(access): State<Arc<RemoteAccess>>,
    Extension(mut auth): Extension<watch::Receiver<u64>>,
    mut request: Request,
) -> Response {
    let Ok(bearer) = HeaderValue::from_str(&format!("Bearer {}", access.engine.token)) else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    request.headers_mut().insert(header::AUTHORIZATION, bearer);
    request.headers_mut().remove(header::COOKIE);
    request.extensions_mut().insert(drift_engine::api::Remote);
    let router = access.api.clone();

    // Lease upgraded sockets to the device credentials so sign-out closes them too.
    if request.headers().contains_key(header::UPGRADE) {
        let lease = drift_engine::api::Lease::default();
        request.extensions_mut().insert(lease.clone());
        let response = router.oneshot(request).await.into_response();
        if response.status() == StatusCode::SWITCHING_PROTOCOLS {
            tokio::spawn(async move {
                tokio::select! {
                    _ = auth.changed() => lease.cancel(),
                    () = lease.ended() => {}
                }
            });
        }
        return response;
    }

    let response = tokio::select! {
        _ = auth.changed() => return (StatusCode::UNAUTHORIZED, "remote access credentials changed").into_response(),
        response = router.oneshot(request) => response.into_response(),
    };
    let (parts, body) = response.into_parts();
    let stream = revoke_on_auth_change(body.into_data_stream(), auth);

    Response::from_parts(parts, Body::from_stream(stream))
}

pub(super) fn revoke_on_auth_change<S>(
    stream: S,
    mut auth: watch::Receiver<u64>,
) -> impl futures_util::Stream<Item = S::Item>
where
    S: futures_util::Stream,
{
    stream.take_until(async move {
        let _ = auth.changed().await;
    })
}
