//! The engine linked into this process, on its own tokio runtime; GPUI owns the main thread.

use std::path::Path;
use std::sync::Arc;

use drift_engine::{Engine, Options, api};
use drift_remote::Signal;
use tokio::runtime::Runtime;
use tokio::sync::mpsc::UnboundedReceiver;

use crate::legacy::Left;

use super::{Answer, Method, Pending, Remote, Socket, Transport, View};

pub struct Local {
    engine: Arc<Engine>,
    api: api::Local,
    runtime: Arc<Runtime>,
}

impl Local {
    /// Sign-ins are kept in a file of the data dir's own unless `app_accounts` asks for the app's keychain. `left` is what 2.6
    /// kept that the engine keeps now.
    pub fn open(data_dir: &Path, app_accounts: bool, left: Left) -> Result<Self, String> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .thread_name("drift-engine")
            .build()
            .map_err(|error| error.to_string())?;
        let options = Options {
            file_credentials: !app_accounts,
            ..Options::default()
        };
        let engine = Engine::open_with(data_dir, options).map_err(|error| error.to_string())?;
        let _entered = runtime.enter();
        left.hand_over(&engine);
        drift_engine::start(&engine);

        Ok(Self {
            api: api::Local::new(engine.clone()),
            engine,
            runtime: Arc::new(runtime),
        })
    }

    /// Remote Access to this engine, and what it has to say.
    pub fn remote(&self) -> (Remote, UnboundedReceiver<Signal>) {
        Remote::new(self.engine.clone(), self.runtime.clone())
    }
}

impl Transport for Local {
    fn request(&self, method: Method, path: String, body: Option<Vec<u8>>) -> Pending<Result<Answer, String>> {
        let api = self.api.clone();
        let answered = self
            .runtime
            .spawn(async move { api.request(method, &path, body).await });

        Box::pin(async move {
            let answer = answered.await.map_err(|error| error.to_string())??;
            Ok(Answer {
                status: answer.status.as_u16(),
                body: answer.body.into(),
            })
        })
    }

    fn events(&self, cursor: Option<u64>) -> Socket {
        let _entered = self.runtime.enter();
        let socket = self.api.events(cursor);
        Socket {
            frames: socket.frames,
            _open: Box::new(socket.incoming),
        }
    }

    fn browser_view(&self, session_id: &str) -> Option<View> {
        let _entered = self.runtime.enter();
        let view = self.api.browser_view(session_id)?;
        Some(View {
            out: view.out,
            inputs: view.inputs,
        })
    }
}
