//! Watching the chosen computer while the app is out of sight, so its user hears of what needs them.

use std::collections::HashSet;
use std::path::PathBuf;
use std::time::Duration;

use drift_types::alert::{Alerts, Raised};
use drift_types::api::{Control, Frame};
use drift_types::event::{Event, SessionStatus};
use drift_types::permission::Request;
use drift_types::remote::Watch;
use drift_types::session::Session;
use futures_util::{SinkExt as _, StreamExt as _};
use serde::de::DeserializeOwned;
use serde_json::json;
use tokio::task::AbortHandle;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::handshake::client::generate_key;
use tokio_tungstenite::tungstenite::{Message, protocol::Role};

use super::{Proxy, Route, Shared, forward};
use crate::Notice;

/// Between two tries to reach the computer, at first and at most.
const FIRST: Duration = Duration::from_secs(3);
const LONGEST: Duration = Duration::from_secs(300);
/// A connection this quiet is asked whether it is still there, as a phone that changes networks is told nothing.
const QUIET: Duration = Duration::from_secs(240);

type Socket = WebSocketStream<reqwest::Upgraded>;

/// What to watch for, kept between launches, and the watch while the app is out of sight.
pub(super) struct Watcher {
    settings: Watch,
    path: PathBuf,
    running: Option<AbortHandle>,
}

impl Watcher {
    pub(super) fn load(path: PathBuf) -> Self {
        let kept = std::fs::read(&path).ok();
        Self {
            settings: kept
                .and_then(|kept| serde_json::from_slice(&kept).ok())
                .unwrap_or_default(),
            path,
            running: None,
        }
    }

    fn stop(&mut self) {
        if let Some(running) = self.running.take() {
            running.abort();
        }
    }
}

/// Where the watch got to, over every connection it makes.
#[derive(Default)]
struct Followed {
    alerts: Alerts,
    cursor: Option<u64>,
    /// The conversations whose end was already told.
    idle: HashSet<String>,
    /// The permissions already told of.
    asked: HashSet<String>,
}

impl Followed {
    fn raise(&mut self, event: &Event) -> Option<Raised> {
        let running = match event {
            Event::SessionStatusChanged { session_id, status } if *status == SessionStatus::Idle => {
                self.idle.insert(session_id.clone())
            }
            Event::SessionStatusChanged { session_id, .. } => !self.idle.remove(session_id),
            _ => true,
        };
        let raised = self.alerts.raise(event, running)?;
        let told = raised.request.as_ref().is_some_and(|id| !self.asked.insert(id.clone()));
        (!told).then_some(raised)
    }
}

impl Shared {
    pub fn watching(&self) -> Watch {
        self.watcher.lock().unwrap().settings.clone()
    }

    pub fn set_watch(&self, settings: Watch) -> std::io::Result<()> {
        let mut watcher = self.watcher.lock().unwrap();
        std::fs::write(&watcher.path, serde_json::to_vec(&settings)?)?;
        watcher.settings = settings;
        if !watcher.settings.on {
            watcher.stop();
        }
        Ok(())
    }

    /// The app went out of sight.
    pub fn hidden(self: &std::sync::Arc<Self>) {
        let mut watcher = self.watcher.lock().unwrap();
        watcher.stop();
        if watcher.settings.on {
            watcher.running = Some(tokio::spawn(watch(self.clone())).abort_handle());
        }
    }

    /// The app is seen again, and its window tells its user itself.
    pub fn shown(&self) {
        self.watcher.lock().unwrap().stop();
    }

    /// Answers a permission from its notification.
    pub async fn reply(&self, request: &str, allow: bool) -> Result<(), String> {
        let route = self.destination().await.map_err(|_| forward::UNREACHABLE)?;
        let reply = if allow { "once" } else { "deny" };
        let sent = route
            .pc
            .client
            .post(route.pc.url(&format!("/engine/permissions/{request}/reply")))
            .bearer_auth(&route.token)
            .json(&json!({ "reply": reply }))
            .send()
            .await
            .map_err(|error| error.to_string())?;
        match sent.status().is_success() {
            true => Ok(()),
            false => Err(format!("the computer answered {}", sent.status())),
        }
    }
}

async fn watch(proxy: Proxy) {
    let mut followed = Followed::default();
    let mut pause = FIRST;
    loop {
        if let Ok(route) = proxy.destination().await {
            if let Some(socket) = connect(&route, followed.cursor).await {
                pause = FIRST;
                follow(&proxy, &route, socket, &mut followed).await;
            }
            forward::drop_route(&proxy, &route);
        }
        tokio::time::sleep(pause).await;
        pause = (pause * 2).min(LONGEST);
    }
}

async fn connect(route: &Route, cursor: Option<u64>) -> Option<Socket> {
    let cursor = cursor.map(|cursor| format!("&cursor={cursor}")).unwrap_or_default();
    let asked = route
        .pc
        .client
        .get(route.pc.url(&format!("/engine/events?alerts=true{cursor}")))
        .bearer_auth(&route.token)
        .header("connection", "upgrade")
        .header("upgrade", "websocket")
        .header("sec-websocket-version", "13")
        .header("sec-websocket-key", generate_key());
    let upgraded = asked.send().await.ok()?.upgrade().await.ok()?;
    Some(WebSocketStream::from_raw_socket(upgraded, Role::Client, None).await)
}

/// Tells of what comes until the connection ends.
async fn follow(proxy: &Shared, route: &Route, mut socket: Socket, followed: &mut Followed) {
    let mut asked = false;
    loop {
        let message = match tokio::time::timeout(QUIET, socket.next()).await {
            Ok(Some(Ok(message))) => message,
            Err(_) if !asked && socket.send(Message::Ping(Vec::new().into())).await.is_ok() => {
                asked = true;
                continue;
            }
            _ => return,
        };
        asked = false;
        let Message::Text(text) = message else { continue };
        match serde_json::from_str::<Frame>(&text) {
            Ok(Frame::Event(envelope)) => {
                followed.cursor = Some(envelope.seq);
                take(proxy, route, &envelope.event, followed).await;
            }
            Ok(Frame::Control(Control::Hello { seq, .. })) => {
                followed.cursor.get_or_insert(seq);
            }
            // Too much was missed to be told event by event; what still waits for an answer is not.
            Ok(Frame::Control(Control::Resync { seq })) => {
                followed.cursor = Some(seq);
                let waiting: Option<Vec<Request>> = read(route, "/engine/permissions").await;
                for request in waiting.unwrap_or_default() {
                    take(proxy, route, &Event::PermissionAsked { request }, followed).await;
                }
            }
            _ => {}
        }
    }
}

async fn take(proxy: &Shared, route: &Route, event: &Event, followed: &mut Followed) {
    if let Event::PermissionReplied { request_id, .. } | Event::QuestionReplied { request_id, .. } = event {
        proxy.host.withdraw(request_id);
    }
    let Some(raised) = followed.raise(event) else { return };
    let settings = proxy.watching();
    if !settings.kinds.contains(&raised.kind) {
        return;
    }
    let session: Option<Session> = read(route, &format!("/engine/sessions/{}", raised.session)).await;
    let subagent = session.as_ref().is_some_and(|session| session.parent_id.is_some());
    if raised.ended && subagent {
        return;
    }

    let say = |key: &str| settings.words.get(key).cloned().unwrap_or_default();
    let title = session.as_ref().map(|session| session.title.as_str());
    let permission = matches!(event, Event::PermissionAsked { .. });
    proxy.host.notify(Notice {
        tag: raised.request.clone().unwrap_or_else(|| raised.session.clone()),
        title: say(raised.title),
        body: raised.says(title, say),
        answers: permission.then(|| [say(ALLOW), say(DENY)]),
        session: raised.session,
    });
}

/// The words on a permission's buttons.
pub const ALLOW: &str = "drift.permissions.decision.allow";
pub const DENY: &str = "drift.permissions.decision.deny";

async fn read<T: DeserializeOwned>(route: &Route, path: &str) -> Option<T> {
    let asked = route.pc.client.get(route.pc.url(path)).bearer_auth(&route.token);
    let answer = asked.send().await.ok()?.error_for_status().ok()?;
    answer.json().await.ok()
}
