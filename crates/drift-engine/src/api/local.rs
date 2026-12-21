//! The API for a client in the engine's own process: the same routes and the same event socket, with no
//! listener, no connection and no token to pass around.

use std::sync::Arc;

use axum::Router;
use axum::body::{Body, Bytes};
use axum::http::{Method, Request, StatusCode, header};
use tower::ServiceExt;

use super::browser::{LocalView, watch_locally};
use super::events::{LocalSocket, attach};
use crate::Engine;

/// What a route answered: its status, and its body whole.
#[derive(Debug)]
pub struct Answer {
    pub status: StatusCode,
    pub body: Bytes,
}

#[derive(Clone)]
pub struct Local {
    engine: Arc<Engine>,
    router: Router,
    bearer: String,
}

impl Local {
    pub fn new(engine: Arc<Engine>) -> Self {
        Self {
            router: super::router(engine.clone()),
            bearer: format!("Bearer {}", engine.token),
            engine,
        }
    }

    /// One request to `path` (query included); a `body` is sent as JSON.
    pub async fn request(&self, method: Method, path: &str, body: Option<Vec<u8>>) -> Result<Answer, String> {
        let mut request = Request::builder()
            .method(method)
            .uri(path)
            .header(header::AUTHORIZATION, &self.bearer);
        if body.is_some() {
            request = request.header(header::CONTENT_TYPE, "application/json");
        }
        let request = request
            .body(body.map_or_else(Body::empty, Body::from))
            .map_err(|error| error.to_string())?;

        let Ok(response) = self.router.clone().oneshot(request).await;
        let status = response.status();
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .map_err(|error| error.to_string())?;

        Ok(Answer { status, body })
    }

    /// The conversation's browser as its pane watches and drives it; `None` when it has none running.
    pub fn browser_view(&self, session_id: &str) -> Option<LocalView> {
        watch_locally(&self.engine, session_id)
    }

    /// An event socket: a hello, what `cursor` missed, then every event as it happens.
    pub fn events(&self, cursor: Option<u64>) -> LocalSocket {
        attach(self.engine.clone(), cursor)
    }
}
