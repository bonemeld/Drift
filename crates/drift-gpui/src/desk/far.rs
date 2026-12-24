//! The engine of another computer this one is linked with, over its Remote Access.

use std::sync::Arc;

use drift_remote_client::line::{Line, Said};
use drift_types::browser::{self, ViewInput};
use tokio::runtime::Handle;
use tokio::sync::mpsc::{self, UnboundedReceiver, unbounded_channel};
use tokio::task::AbortHandle;

use crate::engine::{Answer, Method, Pending, Socket, Transport, View, ViewOut};

/// Events that may wait for the window before the socket is given up, to be read again from where they stopped.
const BEHIND: usize = 16 * 1024;

pub struct Far {
    pub line: Arc<Line>,
    pub runtime: Handle,
}

/// Ends what it is of when dropped.
struct Ends(AbortHandle);

impl Drop for Ends {
    fn drop(&mut self) {
        self.0.abort();
    }
}

impl Transport for Far {
    fn request(&self, method: Method, path: String, body: Option<Vec<u8>>) -> Pending<Result<Answer, String>> {
        let line = self.line.clone();
        let answered = self
            .runtime
            .spawn(async move { line.request(method, &format!("/engine{path}"), body).await });

        Box::pin(async move {
            let (status, body) = answered.await.map_err(|error| error.to_string())??;
            Ok(Answer { status, body })
        })
    }

    fn events(&self, cursor: Option<u64>) -> Socket {
        let (sent, frames) = mpsc::channel(BEHIND);
        let line = self.line.clone();
        let cursor = cursor.map(|cursor| format!("?cursor={cursor}")).unwrap_or_default();
        let reading = self.runtime.spawn(async move {
            let Some(mut wire) = line.socket(&format!("/engine/events{cursor}")).await else {
                return;
            };
            while let Some(said) = wire.next().await {
                let Said::Text(text) = said else { continue };
                // One of a kind this build does not know is passed over.
                if let Ok(frame) = serde_json::from_str(&text)
                    && sent.try_send(frame).is_err()
                {
                    return;
                }
            }
        });
        Socket::new(frames, Ends(reading.abort_handle()))
    }

    fn browser_view(&self, session_id: &str) -> Option<View> {
        let (sent, out) = mpsc::channel(2);
        let (inputs, typed) = unbounded_channel();
        let path = format!("/engine/sessions/{session_id}/browser/view");
        self.runtime.spawn(watch(self.line.clone(), path, typed, sent));
        Some(View { out, inputs })
    }
}

/// Hands on a browser's pictures and notices, and its pane's input, for as long as the pane is there.
async fn watch(line: Arc<Line>, path: String, mut typed: UnboundedReceiver<ViewInput>, sent: mpsc::Sender<ViewOut>) {
    let Some(mut wire) = line.socket(&path).await else {
        return;
    };
    loop {
        let out = tokio::select! {
            said = wire.next() => match said {
                Some(Said::Text(text)) => serde_json::from_str(&text).ok().map(ViewOut::Notice),
                Some(Said::Bytes(bytes)) => {
                    browser::Frame::decode(&bytes).map(|frame| ViewOut::Frame(Arc::new(frame)))
                }
                None => return,
            },
            input = typed.recv() => {
                let Some(input) = input else { return };
                if let Ok(text) = serde_json::to_string(&input)
                    && !wire.say(text).await
                {
                    return;
                }
                None
            }
        };
        if let Some(out) = out
            && sent.send(out).await.is_err()
        {
            return;
        }
    }
}
