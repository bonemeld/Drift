//! The engine behind the page's own origin, over fetch and WebSocket; the server that gave the page passes both on.

use std::sync::Arc;

use drift_types::browser::{self, ViewInput};
use js_sys::{ArrayBuffer, Uint8Array};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::sync::oneshot;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast as _, JsValue};
use wasm_bindgen_futures::{JsFuture, spawn_local};
use web_sys::{BinaryType, Headers, MessageEvent, RequestInit, Response, WebSocket};

use crate::engine::{Answer, Method, Pending, Socket, Transport, View, ViewOut};

/// Events that may wait for the window before the socket is given up, to be read again from where they stopped.
const BEHIND: usize = 16 * 1024;

pub struct Origin;

impl Transport for Origin {
    fn request(&self, method: Method, path: String, body: Option<Vec<u8>>) -> Pending<Result<Answer, String>> {
        let (done, answered) = oneshot::channel();
        spawn_local(async move {
            let answer = fetch(&method, &format!("/engine{path}"), body.as_deref()).await;
            if matches!(&answer, Ok(answer) if answer.status == 401) {
                leave_when_signed_out().await;
            }
            done.send(answer.map_err(|error| said(&error))).ok();
        });
        Box::pin(async move { answered.await.map_err(|error| error.to_string())? })
    }

    fn events(&self, cursor: Option<u64>) -> Socket {
        let (sent, frames) = mpsc::channel(BEHIND);
        let path = cursor.map_or_else(|| "/events".to_string(), |cursor| format!("/events?cursor={cursor}"));
        let (wire, mut heard) = Wire::open(&path);
        let closing = Closer(wire.says.clone());
        spawn_local(async move {
            let _open = wire;
            while let Some(said) = heard.recv().await {
                match said {
                    Said::Text(text) => {
                        let taken = serde_json::from_str(&text).map(|frame| sent.try_send(frame).is_ok());
                        if !taken.unwrap_or(true) {
                            return;
                        }
                    }
                    Said::Closed => return,
                    Said::Open | Said::Bytes(_) => {}
                }
            }
        });
        Socket::new(frames, closing)
    }

    fn browser_view(&self, session_id: &str) -> Option<View> {
        let (sent, out) = mpsc::channel(2);
        let (inputs, typed) = unbounded_channel();
        let (wire, heard) = Wire::open(&format!("/sessions/{session_id}/browser/view"));
        spawn_local(watch(wire, heard, typed, sent));
        Some(View { out, inputs })
    }
}

/// Hands on a browser's pictures and notices, and its pane's input once the socket is open.
async fn watch(
    wire: Wire,
    mut heard: UnboundedReceiver<Said>,
    typed: UnboundedReceiver<ViewInput>,
    sent: mpsc::Sender<ViewOut>,
) {
    let mut typed = Some(typed);
    while let Some(first) = heard.recv().await {
        // Only the newest picture is worth drawing when several wait.
        let mut picture = None;
        let waiting = std::iter::once(first).chain(std::iter::from_fn(|| heard.try_recv().ok()));
        let mut notices = Vec::new();
        for said in waiting.collect::<Vec<_>>() {
            match said {
                Said::Open => {
                    if let Some(typed) = typed.take() {
                        spawn_local(pass_on(wire.socket.clone(), typed));
                    }
                }
                Said::Text(text) => notices.extend(serde_json::from_str(&text)),
                Said::Bytes(bytes) => picture = browser::Frame::decode(&bytes),
                Said::Closed => return,
            }
        }
        let notices = notices.into_iter().map(ViewOut::Notice);
        for out in notices.chain(picture.map(|frame| ViewOut::Frame(Arc::new(frame)))) {
            if sent.send(out).await.is_err() {
                return;
            }
        }
    }
}

/// Sends a pane's input for as long as the pane is there.
async fn pass_on(socket: WebSocket, mut typed: UnboundedReceiver<ViewInput>) {
    while let Some(input) = typed.recv().await {
        if let Ok(text) = serde_json::to_string(&input) {
            socket.send_with_str(&text).ok();
        }
    }
    socket.close().ok();
}

/// What a socket has to say.
enum Said {
    Open,
    Text(String),
    Bytes(Vec<u8>),
    Closed,
}

/// Ends the reading of a socket when dropped, which closes it.
struct Closer(UnboundedSender<Said>);

impl Drop for Closer {
    fn drop(&mut self) {
        self.0.send(Said::Closed).ok();
    }
}

/// An open socket, closed when dropped.
struct Wire {
    socket: WebSocket,
    says: UnboundedSender<Said>,
    _heard: Closure<dyn FnMut(MessageEvent)>,
    _opened: Closure<dyn FnMut()>,
    _closed: Closure<dyn FnMut()>,
}

impl Wire {
    fn open(path: &str) -> (Self, UnboundedReceiver<Said>) {
        let (says, said) = unbounded_channel();
        let socket = WebSocket::new(&format!("{}/engine{path}", origin().replacen("http", "ws", 1)))
            .expect("the page's own origin makes a socket address");
        socket.set_binary_type(BinaryType::Arraybuffer);
        let tell = says.clone();
        let heard = Closure::new(move |event: MessageEvent| {
            let data = event.data();
            let said = match data.dyn_ref::<ArrayBuffer>() {
                Some(buffer) => Said::Bytes(Uint8Array::new(buffer).to_vec()),
                None => Said::Text(data.as_string().unwrap_or_default()),
            };
            tell.send(said).ok();
        });
        let tell = says.clone();
        let opened = Closure::new(move || {
            tell.send(Said::Open).ok();
        });
        let tell = says.clone();
        let closed = Closure::new(move || {
            tell.send(Said::Closed).ok();
        });
        socket.set_onmessage(Some(heard.as_ref().unchecked_ref()));
        socket.set_onopen(Some(opened.as_ref().unchecked_ref()));
        socket.set_onclose(Some(closed.as_ref().unchecked_ref()));
        let wire = Self {
            socket,
            says,
            _heard: heard,
            _opened: opened,
            _closed: closed,
        };
        (wire, said)
    }
}

impl Drop for Wire {
    fn drop(&mut self) {
        self.socket.set_onmessage(None);
        self.socket.set_onopen(None);
        self.socket.set_onclose(None);
        self.socket.close().ok();
    }
}

fn origin() -> String {
    web_sys::window()
        .and_then(|window| window.location().origin().ok())
        .unwrap_or_default()
}

pub fn said(error: &JsValue) -> String {
    match error.dyn_ref::<js_sys::Error>() {
        Some(error) => error.message().into(),
        None => format!("{error:?}"),
    }
}

/// Whether the page is the phone app's, whose own server on the phone gave it.
pub fn in_app() -> bool {
    web_sys::window()
        .and_then(|window| window.location().pathname().ok())
        .is_some_and(|path| path.starts_with("/app"))
}

/// At the phone app's page of computers, why the last one could not be reached, if that is what led here.
pub fn at_computers() -> Option<Option<String>> {
    let page = web_sys::window()?.location();
    if page.pathname().ok()? != "/app/computers" {
        return None;
    }
    let search = page.search().unwrap_or_default();
    let query = url::form_urlencoded::parse(search.trim_start_matches('?').as_bytes());
    let mut problems = query.filter(|(name, _)| name == "problem");
    Some(problems.next().map(|(_, problem)| problem.into_owned()))
}

pub async fn fetch(method: &Method, path: &str, body: Option<&[u8]>) -> Result<Answer, JsValue> {
    let window = web_sys::window().ok_or("there is no window")?;
    let request = RequestInit::new();
    request.set_method(method.as_str());
    if let Some(body) = body {
        let headers = Headers::new()?;
        headers.set("content-type", "application/json")?;
        request.set_headers(&headers);
        request.set_body(&Uint8Array::from(body));
    }
    let answer = JsFuture::from(window.fetch_with_str_and_init(&format!("{}{path}", origin()), &request)).await?;
    let answer: Response = answer.dyn_into()?;
    let bytes = JsFuture::from(answer.array_buffer()?).await?;
    Ok(Answer {
        status: answer.status(),
        body: Uint8Array::new(&bytes).to_vec(),
    })
}

/// A device let go, or one whose sign-in ran out, goes back to where it signs in.
async fn leave_when_signed_out() {
    let me = fetch(&Method::GET, "/auth/me", None).await;
    if matches!(me, Ok(answer) if answer.status == 401) {
        go(sign_in());
    }
}

/// Where this device picks a computer or signs in.
pub fn sign_in() -> &'static str {
    match in_app() {
        true => "/app/computers",
        false => "/companion",
    }
}

pub fn go(path: &str) {
    if let Some(window) = web_sys::window() {
        window.location().replace(path).ok();
    }
}

/// Hands the page's storage to the phone app, which keeps it: the app's address, and so the browser's own storage,
/// is new at every launch.
pub fn save_storage() {
    if !in_app() {
        return;
    }
    let Some(storage) = web_sys::window().and_then(|window| window.local_storage().ok()?) else {
        return;
    };
    let kept: std::collections::BTreeMap<String, String> = (0..storage.length().unwrap_or_default())
        .filter_map(|index| {
            let key = storage.key(index).ok()??;
            let value = storage.get_item(&key).ok()??;
            Some((key, value))
        })
        .collect();
    let sequence = SEQUENCE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let page = PAGE.get_or_init(|| format!("{}", js_sys::Date::now()));
    let path = format!("/app/api/storage?page={page}&sequence={sequence}");
    spawn_local(async move {
        let Ok(body) = serde_json::to_vec(&kept) else { return };
        if let Err(error) = fetch(&Method::PUT, &path, Some(&body)).await {
            eprintln!("drift: preferences not saved: {}", said(&error));
        }
    });
}

static SEQUENCE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
static PAGE: std::sync::OnceLock<String> = std::sync::OnceLock::new();

#[derive(Deserialize)]
struct Refused {
    error: String,
}

/// Asks the phone app itself, rather than the engine.
pub fn call<T: DeserializeOwned + Send + 'static>(
    method: Method,
    path: &'static str,
    body: Option<Vec<u8>>,
) -> Pending<Result<T, String>> {
    let (done, answered) = oneshot::channel();
    spawn_local(async move {
        let answer = fetch(&method, &format!("/app/api{path}"), body.as_deref()).await;
        done.send(
            answer
                .map_err(|error| said(&error))
                .and_then(|answer| match (200..300).contains(&answer.status) {
                    true => serde_json::from_slice(&answer.body).map_err(|error| error.to_string()),
                    false => Err(serde_json::from_slice::<Refused>(&answer.body).map_or_else(
                        |_| format!("the app answered {}", answer.status),
                        |refused| refused.error,
                    )),
                }),
        )
        .ok();
    });
    Box::pin(async move { answered.await.map_err(|error| error.to_string())? })
}
