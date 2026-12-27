//! An HTML file as pictures of its whole page, drawn once by a hidden browser that runs no scripts and has no network:
//! each request it makes is answered here, with a picture, style or font from this computer, or refused.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};
use serde_json::{Value, json};
use tokio::sync::{Notify, mpsc};

use super::cdp::{CdpError, Connection, Event};
use super::launch::{self, Launched, Options};
use crate::browser::{Kind, Window, profiles};
use crate::platform::process::Tree;
use drift_types::api::PageStill;

/// A name no network has, which the page and what is beside it are served under.
const ORIGIN: &str = "http://drift.invalid/";
const POLICY: &str = "default-src 'none'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; font-src 'self' data:; \
                      form-action 'none'; base-uri 'none'";
const LOAD_WAIT: Duration = Duration::from_secs(10);
/// A picture is at most this tall in device pixels, which every graphics card can hold.
const SLICE: f64 = 4096.0;
/// A page is drawn down to here, in device pixels.
const TALLEST: f64 = 32768.0;
const LARGEST_FILE: u64 = 10 * 1024 * 1024;
const PLAIN: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'/')
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~');

/// Which files the page may be given.
pub(crate) type Allowed = Arc<dyn Fn(&Path) -> Option<PathBuf> + Send + Sync>;

pub(crate) struct Wanted {
    pub(crate) kind: Kind,
    pub(crate) program: PathBuf,
    pub(crate) profile: PathBuf,
    pub(crate) page: PathBuf,
    pub(crate) width: f64,
    pub(crate) scale: f64,
    pub(crate) allowed: Allowed,
}

/// Ends the browser and removes its profile, however the drawing ends.
struct Ending {
    tree: Tree,
    profile: PathBuf,
}

impl Drop for Ending {
    fn drop(&mut self) {
        self.tree.kill();
        let profile = std::mem::take(&mut self.profile);
        tokio::spawn(async move { profiles::remove(&profile).await });
    }
}

pub(crate) async fn draw(wanted: Wanted) -> Result<PageStill, String> {
    let options = Options {
        window: Window::Hidden,
        integrated_auth: &[],
        offline: true,
    };
    let Launched { child, tree, port, url } = launch::launch(wanted.kind, &wanted.program, &wanted.profile, &options)
        .await
        .map_err(|error| error.to_string())?;
    let _child = child;
    let _ending = Ending {
        tree,
        profile: wanted.profile.clone(),
    };
    let (cdp, events) = Connection::connect(&url, port)
        .await
        .map_err(|error| error.to_string())?;

    captured(cdp, events, &wanted).await.map_err(|error| error.to_string())
}

async fn captured(
    cdp: Arc<Connection>,
    events: mpsc::UnboundedReceiver<Event>,
    wanted: &Wanted,
) -> Result<PageStill, CdpError> {
    let blank = json!({ "url": "about:blank" });
    let target = cdp.call("Target.createTarget", blank, None).await?["targetId"].take();
    let attach = json!({ "targetId": target, "flatten": true });
    let session = cdp.call("Target.attachToTarget", attach, None).await?["sessionId"].take();
    let session = session.as_str().unwrap_or_default().to_string();
    let call = |method: &'static str, params: Value| {
        let (cdp, session) = (cdp.clone(), session.clone());
        async move { cdp.call(method, params, Some(&session)).await }
    };

    let loaded = Arc::new(Notify::new());
    let answering = Answering {
        cdp: cdp.clone(),
        session: session.clone(),
        page: address(&wanted.page),
        allowed: wanted.allowed.clone(),
        loaded: loaded.clone(),
    };
    tokio::spawn(answering.run(events));

    let metrics = json!({
        "width": wanted.width, "height": launch::HEIGHT, "deviceScaleFactor": wanted.scale, "mobile": false,
    });
    call("Page.enable", json!({})).await?;
    call("Emulation.setScriptExecutionDisabled", json!({ "value": true })).await?;
    call("Emulation.setDeviceMetricsOverride", metrics).await?;
    call("Fetch.enable", json!({ "patterns": [{ "urlPattern": "*" }] })).await?;
    call("Page.navigate", json!({ "url": address(&wanted.page) })).await?;
    // A page whose files never finish is drawn as far as it got.
    let _ = tokio::time::timeout(LOAD_WAIT, loaded.notified()).await;

    let whole = call("Page.getLayoutMetrics", json!({})).await?["cssContentSize"]["height"]
        .as_f64()
        .unwrap_or_default()
        .max(1.0);
    let height = whole.min((TALLEST / wanted.scale).floor());
    let slice = (SLICE / wanted.scale).floor();
    let mut slices = Vec::new();
    let mut top = 0.0;
    while top < height {
        let tall = slice.min(height - top);
        let clip = json!({ "x": 0, "y": top, "width": wanted.width, "height": tall, "scale": 1 });
        let shot = json!({ "format": "png", "clip": clip, "captureBeyondViewport": true });
        let data = call("Page.captureScreenshot", shot).await?["data"].take();
        slices.push(data.as_str().unwrap_or_default().to_string());
        top += tall;
    }

    Ok(PageStill {
        width: wanted.width,
        height,
        cut: height < whole,
        slices,
    })
}

/// Answers each request of the page as it comes.
struct Answering {
    cdp: Arc<Connection>,
    session: String,
    page: String,
    allowed: Allowed,
    loaded: Arc<Notify>,
}

impl Answering {
    async fn run(self, mut events: mpsc::UnboundedReceiver<Event>) {
        let this = Arc::new(self);
        while let Some(event) = events.recv().await {
            match event.method.as_str() {
                "Page.loadEventFired" => this.loaded.notify_one(),
                "Fetch.requestPaused" => {
                    tokio::spawn(answer(this.clone(), event.params));
                }
                _ => {}
            }
        }
    }

    /// The file a request is for and its type; the page itself is the only document.
    fn file(&self, url: &str) -> Option<(PathBuf, &'static str)> {
        if url == self.page {
            return Some((path(url)?, "text/html; charset=utf-8"));
        }
        let path = path(url)?;
        let kind = kind(path.extension()?.to_str()?)?;
        Some((path, kind))
    }
}

async fn answer(this: Arc<Answering>, request: Value) {
    let id = &request["requestId"];
    let file = this.file(request["request"]["url"].as_str().unwrap_or_default());
    let found = match file {
        Some((path, kind)) => read(&this.allowed, &path).await.map(|bytes| (bytes, kind)),
        None => None,
    };
    let (method, params) = match found {
        Some((bytes, kind)) => {
            let headers = json!([
                { "name": "Content-Type", "value": kind },
                { "name": "Content-Security-Policy", "value": POLICY },
                { "name": "X-Content-Type-Options", "value": "nosniff" },
            ]);
            let body = BASE64.encode(bytes);
            (
                "Fetch.fulfillRequest",
                json!({ "requestId": id, "responseCode": 200, "responseHeaders": headers, "body": body }),
            )
        }
        // Going elsewhere is called off, which leaves the page as it is; refused, an error page would take its place.
        None if request["resourceType"] == "Document" => (
            "Fetch.failRequest",
            json!({ "requestId": id, "errorReason": "Aborted" }),
        ),
        None => (
            "Fetch.failRequest",
            json!({ "requestId": id, "errorReason": "BlockedByClient" }),
        ),
    };
    this.cdp.send(method, params, Some(&this.session));
}

async fn read(allowed: &Allowed, path: &Path) -> Option<Vec<u8>> {
    let path = allowed(path)?;
    let found = tokio::fs::metadata(&path).await.ok()?;
    if !found.is_file() || found.len() > LARGEST_FILE {
        return None;
    }
    tokio::fs::read(&path).await.ok()
}

fn address(path: &Path) -> String {
    let path = path.to_string_lossy().replace('\\', "/");
    format!("{ORIGIN}{}", utf8_percent_encode(path.trim_start_matches('/'), PLAIN))
}

fn path(url: &str) -> Option<PathBuf> {
    let rest = url.strip_prefix(ORIGIN)?;
    let rest = &rest[..rest.find(['?', '#']).unwrap_or(rest.len())];
    let rest = percent_decode_str(rest).decode_utf8().ok()?;
    Some(match cfg!(windows) {
        true => PathBuf::from(rest.as_ref()),
        false => PathBuf::from(format!("/{rest}")),
    })
}

fn kind(extension: &str) -> Option<&'static str> {
    Some(match extension.to_ascii_lowercase().as_str() {
        "css" => "text/css",
        "png" => "image/png",
        "jpg" | "jpeg" | "jfif" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "bmp" => "image/bmp",
        "ico" => "image/x-icon",
        "svg" => "image/svg+xml",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_and_what_is_beside_it_have_addresses_that_lead_back() {
        let page = match cfg!(windows) {
            true => r"C:\my docs\100% #1.html",
            false => "/my docs/100% #1.html",
        };
        let at = address(Path::new(page));
        assert!(at.starts_with(ORIGIN) && !at.contains(['#', ' ']), "{at}");
        assert_eq!(path(&at), Some(PathBuf::from(page.replace('\\', "/"))));
        assert_eq!(path("https://example.com/a.png"), None);
        assert_eq!(kind("js"), None);
        assert_eq!(kind("html"), None);
    }
}
