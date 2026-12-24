//! A linked computer's engine, asked directly: what a desktop's window uses in place of the proxy a WebView needs.
//! Several can be open at once, each its own computer's.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::{SinkExt as _, StreamExt as _};
use reqwest::{Method, StatusCode, header};
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::handshake::client::generate_key;
use tokio_tungstenite::tungstenite::{Message, protocol::Role};

use crate::pc::{self, PcError};
use crate::proxy::{Proxy, Route};

/// A connection this quiet is asked whether it is still there, as a device that changes networks is told nothing.
const QUIET: Duration = Duration::from_secs(240);

pub struct Line {
    linked: Proxy,
    id: String,
    route: Mutex<Option<Route>>,
    /// Held while looking for the computer, so a burst of requests looks once.
    reaching: tokio::sync::Mutex<()>,
}

/// What a computer sends over a socket.
pub enum Said {
    Text(String),
    Bytes(Vec<u8>),
}

/// An open socket to a computer.
pub struct Wire {
    socket: WebSocketStream<reqwest::Upgraded>,
    asked: bool,
}

impl Line {
    /// The line to the computer `linked` has by `id`; nothing is reached until it is used.
    pub fn new(linked: Proxy, id: String) -> Arc<Self> {
        Arc::new(Self {
            linked,
            id,
            route: Mutex::default(),
            reaching: tokio::sync::Mutex::new(()),
        })
    }

    /// Reaches the computer, by whichever of its addresses answers, unless it was already.
    pub async fn open(&self) -> Result<Route, PcError> {
        let known = || self.route.lock().unwrap().clone();
        if let Some(route) = known() {
            return Ok(route);
        }
        let _one_search = self.reaching.lock().await;
        if let Some(route) = known() {
            return Ok(route);
        }
        let computer = self.linked.computers.lock().unwrap().get(&self.id).cloned();
        let computer = computer.ok_or_else(|| PcError::SignedOut("this computer".into()))?;
        let (pc, reach) = pc::reach(&computer).await?;
        let refreshed = self
            .linked
            .computers
            .lock()
            .unwrap()
            .refresh(&self.id, &pc.endpoint, reach);
        if let Err(error) = refreshed {
            eprintln!("drift: where {} is was not saved: {error}", computer.name);
        }
        let route = Route {
            id: computer.id,
            pc,
            token: computer.token,
        };
        *self.route.lock().unwrap() = Some(route.clone());
        Ok(route)
    }

    /// Looks for the computer again at the next use.
    fn drop_route(&self) {
        *self.route.lock().unwrap() = None;
    }

    /// One request to `path`, with a JSON `body`: its status and what it answered.
    pub async fn request(&self, method: Method, path: &str, body: Option<Vec<u8>>) -> Result<(u16, Vec<u8>), String> {
        let route = self.open().await.map_err(|error| error.to_string())?;
        let mut asked = route
            .pc
            .client
            .request(method, route.pc.url(path))
            .bearer_auth(&route.token);
        if let Some(body) = body {
            asked = asked.header(header::CONTENT_TYPE, "application/json").body(body);
        }
        let answered = asked.send().await;
        // Signed out, the next look says so in words; unreachable, it tries the computer's other addresses.
        if answered
            .as_ref()
            .map_or(true, |answer| answer.status() == StatusCode::UNAUTHORIZED)
        {
            self.drop_route();
        }
        let answered = answered.map_err(|_| crate::proxy::UNREACHABLE)?;
        let status = answered.status().as_u16();
        let body = answered.bytes().await.map_err(|error| error.to_string())?;
        Ok((status, body.into()))
    }

    /// Opens a socket at `path`; none when the computer cannot be reached or has none there.
    pub async fn socket(&self, path: &str) -> Option<Wire> {
        let route = self.open().await.ok()?;
        let wire = Wire::open(&route, path).await;
        if wire.is_none() {
            self.drop_route();
        }
        wire
    }
}

impl Wire {
    pub(crate) async fn open(route: &Route, path: &str) -> Option<Self> {
        let asked = route
            .pc
            .client
            .get(route.pc.url(path))
            .bearer_auth(&route.token)
            .header(header::CONNECTION, "upgrade")
            .header(header::UPGRADE, "websocket")
            .header(header::SEC_WEBSOCKET_VERSION, "13")
            .header(header::SEC_WEBSOCKET_KEY, generate_key());
        let upgraded = asked.send().await.ok()?.upgrade().await.ok()?;
        Some(Self {
            socket: WebSocketStream::from_raw_socket(upgraded, Role::Client, None).await,
            asked: false,
        })
    }

    /// What comes next; none once the connection is over.
    pub async fn next(&mut self) -> Option<Said> {
        loop {
            let message = match tokio::time::timeout(QUIET, self.socket.next()).await {
                Ok(Some(Ok(message))) => message,
                Err(_) if !self.asked => {
                    self.socket.send(Message::Ping(Vec::new().into())).await.ok()?;
                    self.asked = true;
                    continue;
                }
                _ => return None,
            };
            self.asked = false;
            match message {
                Message::Text(text) => return Some(Said::Text(text.to_string())),
                Message::Binary(bytes) => return Some(Said::Bytes(bytes.into())),
                Message::Close(_) => return None,
                _ => {}
            }
        }
    }

    /// Whether `text` was sent.
    pub async fn say(&mut self, text: String) -> bool {
        self.socket.send(Message::Text(text.into())).await.is_ok()
    }
}
