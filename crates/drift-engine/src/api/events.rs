use std::sync::Arc;

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Query, State};
use axum::response::Response;
use serde::{Deserialize, Serialize};
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::mpsc;
use utoipa::{IntoParams, ToSchema};

use super::error::ErrorBody;
use crate::Engine;
use crate::event::{Envelope, Replay};

/// Everything the server writes to the socket.
#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(untagged)]
pub enum Frame {
    Control(Control),
    Event(Box<Envelope>),
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(tag = "type")]
pub enum Control {
    /// First frame. A client without a cursor, or one that knew another `instance`, hydrates and then trusts events after `seq`.
    #[serde(rename = "hello")]
    Hello {
        version: String,
        instance: String,
        seq: u64,
    },
    /// The cursor was too old to replay: hydrate again, then trust events after `seq`.
    #[serde(rename = "resync")]
    Resync { seq: u64 },
    /// How a `question.reply` sent on this socket ended; only the socket that sent it hears.
    #[serde(rename = "question.result", rename_all = "camelCase")]
    QuestionResult {
        request_id: String,
        ok: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        error: Option<ErrorBody>,
    },
}

#[derive(Deserialize, IntoParams)]
pub(super) struct EventsQuery {
    /// Last `seq` the client has applied; omit on first connect.
    pub cursor: Option<u64>,
}

/// Set by a host that serves the engine to others (the remote gateway): the socket closes once it is
/// cancelled, as when the device that opened it is signed out, so nothing it holds outlives its access.
/// The socket cancels it too when it ends, so the host can stop watching for that.
#[derive(Clone, Default)]
pub struct Lease(pub tokio_util::sync::CancellationToken);

impl Lease {
    pub fn cancel(&self) {
        self.0.cancel();
    }

    pub async fn ended(&self) {
        self.0.cancelled().await;
    }
}

#[utoipa::path(
    get,
    path = "/events",
    operation_id = "events",
    params(EventsQuery),
    responses((status = 101, description = "WebSocket; every message is a Frame"))
)]
pub(super) async fn get(
    State(engine): State<Arc<Engine>>,
    Query(query): Query<EventsQuery>,
    lease: Option<axum::Extension<Lease>>,
    ws: WebSocketUpgrade,
) -> Response {
    let lease = lease.map(|axum::Extension(Lease(token))| token).unwrap_or_default();
    ws.on_upgrade(move |socket| async move {
        let _ended = lease.clone().drop_guard();
        run(engine, socket, query.cursor, lease).await;
    })
}

/// What carries a socket's frames: a WebSocket to a client elsewhere, or channels to one in this process.
trait Wire: Send {
    /// False once the client has gone.
    fn send(&mut self, frame: Frame) -> impl Future<Output = bool> + Send;
    /// The client's next message; `None` once it has gone.
    fn recv(&mut self) -> impl Future<Output = Option<Incoming>> + Send;
}

impl Wire for WebSocket {
    async fn send(&mut self, frame: Frame) -> bool {
        let text = serde_json::to_string(&frame).expect("frames are always serialisable");
        WebSocket::send(self, Message::Text(text.into())).await.is_ok()
    }

    async fn recv(&mut self) -> Option<Incoming> {
        loop {
            match WebSocket::recv(self).await? {
                Ok(Message::Text(text)) => {
                    if let Ok(incoming) = serde_json::from_str(&text) {
                        return Some(incoming);
                    }
                }
                Ok(Message::Close(_)) | Err(_) => return None,
                Ok(_) => {}
            }
        }
    }
}

/// The engine's end of a socket held in this process: frames cross as values, nothing is serialised.
struct Channels {
    frames: mpsc::Sender<Frame>,
    incoming: mpsc::UnboundedReceiver<Incoming>,
}

impl Wire for Channels {
    async fn send(&mut self, frame: Frame) -> bool {
        self.frames.send(frame).await.is_ok()
    }

    async fn recv(&mut self) -> Option<Incoming> {
        self.incoming.recv().await
    }
}

/// A client's end of an event socket in the engine's own process; dropping it closes the socket.
pub struct LocalSocket {
    pub frames: mpsc::Receiver<Frame>,
    pub incoming: mpsc::UnboundedSender<Incoming>,
}

/// Frames waiting for a client in this process before the socket waits for it, as a full TCP buffer would.
const LOCAL_BUFFER: usize = 1024;

/// Opens an event socket for a client in this process: the same hello, replay and live events a WebSocket gets.
pub(super) fn attach(engine: Arc<Engine>, cursor: Option<u64>) -> LocalSocket {
    let (frames, client_frames) = mpsc::channel(LOCAL_BUFFER);
    let (client_incoming, incoming) = mpsc::unbounded_channel();
    let wire = Channels { frames, incoming };
    tokio::spawn(run(engine, wire, cursor, tokio_util::sync::CancellationToken::new()));

    LocalSocket {
        frames: client_frames,
        incoming: client_incoming,
    }
}

struct Client<W> {
    wire: W,
    last: u64,
}

impl<W: Wire> Client<W> {
    async fn send(&mut self, frame: Frame) -> bool {
        self.wire.send(frame).await
    }

    async fn send_event(&mut self, envelope: Envelope) -> bool {
        self.last = envelope.seq;
        self.send(Frame::Event(Box::new(envelope))).await
    }

    async fn resync(&mut self, seq: u64) -> bool {
        self.last = seq;
        self.send(Frame::Control(Control::Resync { seq })).await
    }

    /// Delivers a replay batch, or tells the client to hydrate if the batch is gone.
    async fn catch_up(&mut self, seq: u64, replay: Replay) -> bool {
        match replay {
            Replay::Stale => self.resync(seq).await,
            Replay::Events(events) => {
                for event in events {
                    if !self.send_event(event).await {
                        return false;
                    }
                }
                true
            }
        }
    }
}

/// Numbers each socket, so what it says it has open is its own and ends with it.
static SOCKETS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Forgets the workspace a socket had open once it closes, however it closes.
struct Opened {
    engine: Arc<Engine>,
    socket: u64,
}

impl Drop for Opened {
    fn drop(&mut self) {
        self.engine.mcp.set_open(self.socket, None);
    }
}

async fn run<W: Wire>(engine: Arc<Engine>, wire: W, cursor: Option<u64>, lease: tokio_util::sync::CancellationToken) {
    let opened = Opened {
        engine: engine.clone(),
        socket: SOCKETS.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
    };

    // Hello first, then whatever the cursor missed.
    let attached = engine.hub.attach(cursor);
    let mut rx = attached.rx;
    let mut client = Client {
        wire,
        last: cursor.unwrap_or(attached.seq),
    };
    let hello = Control::Hello {
        version: crate::VERSION.into(),
        instance: engine.hub.instance.clone(),
        seq: attached.seq,
    };
    if !client.send(Frame::Control(hello)).await || !client.catch_up(attached.seq, attached.replay).await {
        return;
    }

    let (results, mut finished) = mpsc::unbounded_channel();
    loop {
        tokio::select! {
            () = lease.cancelled() => return,
            Some(result) = finished.recv() => if !client.send(Frame::Control(result)).await { return },
            received = rx.recv() => match received {
                Ok(envelope) => if !client.send_event(envelope).await { return },
                Err(RecvError::Lagged(_)) => {
                    let again = engine.hub.attach(Some(client.last));
                    rx = again.rx;
                    if !client.catch_up(again.seq, again.replay).await { return }
                }
                Err(RecvError::Closed) => return,
            },
            incoming = client.wire.recv() => match incoming {
                Some(incoming) => handle(&engine, opened.socket, incoming, &results),
                None => return,
            },
        }
    }
}

/// Replies can ride the socket so a permission prompt never waits on a new HTTP connection.
#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(tag = "type")]
pub enum Incoming {
    #[serde(rename = "permission.reply", rename_all = "camelCase")]
    PermissionReply {
        request_id: String,
        #[serde(flatten)]
        body: crate::permission::ReplyBody,
    },
    /// Answers absent means the user declined. Its outcome comes back as `question.result`.
    #[serde(rename = "question.reply", rename_all = "camelCase")]
    QuestionReply {
        request_id: String,
        answers: Option<Vec<Vec<String>>>,
    },
    /// The workspace folder this client shows now, or none: its stdio MCP servers keep running while any client has it open.
    #[serde(rename = "workspace.open", rename_all = "camelCase")]
    WorkspaceOpen { directory: Option<String> },
}

fn handle(engine: &Arc<Engine>, socket: u64, incoming: Incoming, results: &mpsc::UnboundedSender<Control>) {
    match incoming {
        Incoming::PermissionReply { request_id, body } => {
            let _ = engine.permissions.reply(&engine.hub, &request_id, body);
        }
        // An async answer is saved before its card closes, which takes a moment; the socket does not wait for it.
        Incoming::QuestionReply { request_id, answers } => {
            let (engine, results) = (engine.clone(), results.clone());
            tokio::spawn(async move {
                let error = engine
                    .answer_question(&request_id, answers)
                    .await
                    .err()
                    .map(|error| super::questions::answer_error(error).body);
                let _ = results.send(Control::QuestionResult {
                    request_id,
                    ok: error.is_none(),
                    error,
                });
            });
        }
        Incoming::WorkspaceOpen { directory } => {
            engine.mcp.set_open(
                socket,
                directory.map(|directory| crate::tool::canonical(std::path::Path::new(&directory))),
            );
        }
    }
}
