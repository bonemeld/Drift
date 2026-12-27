//! Remote Access in this process: the gateway other devices reach this computer's engine through.

use std::borrow::Cow;
use std::future::Future;
use std::sync::Arc;

use drift_engine::Engine;
use drift_remote::{RemoteAccess, RemoteError, Signal};
use tokio::runtime::Runtime;
use tokio::sync::{OnceCell, mpsc};

use super::install::Install;
use crate::engine::{Error, Pending};

/// This window built for a browser, by `scripts/web-app.ts`; none in an exe built without it.
#[derive(rust_embed::RustEmbed)]
#[folder = "web/dist"]
#[allow_missing = true]
struct Page;

fn page(path: &str) -> Option<Cow<'static, [u8]>> {
    Page::get(path).map(|file| file.data)
}

#[derive(Clone)]
pub struct Remote {
    engine: Arc<Engine>,
    runtime: Arc<Runtime>,
    signals: mpsc::UnboundedSender<Signal>,
    /// Loaded at its first use, as its first ever makes a certificate, which the window need not wait for.
    access: Arc<OnceCell<Arc<RemoteAccess>>>,
}

impl Remote {
    pub(super) fn new(engine: Arc<Engine>, runtime: Arc<Runtime>) -> (Self, mpsc::UnboundedReceiver<Signal>) {
        let (signals, heard) = mpsc::unbounded_channel();
        let remote = Self {
            engine,
            runtime,
            signals,
            access: Arc::default(),
        };

        (remote, heard)
    }

    /// Closes everything this process keeps open, as Drift closes: the gateway, background commands and browsers.
    pub fn close(&self) {
        if let Some(access) = self.access.get() {
            access.close();
        }
        self.engine.processes.stop_all();
        self.engine.browsers.stop_all();
    }

    /// What other devices know this computer by, once it has let any look.
    pub(super) fn id(&self) -> Option<String> {
        self.access.get().map(|access| access.id())
    }

    pub(super) fn runtime(&self) -> tokio::runtime::Handle {
        self.runtime.handle().clone()
    }

    /// Does `work` on the engine's runtime, which anything on the network needs.
    pub fn spawn<T: Send + 'static>(
        &self,
        work: impl Future<Output = Result<T, String>> + Send + 'static,
    ) -> Pending<Result<T, String>> {
        let done = self.runtime.spawn(work);
        Box::pin(async move { done.await.map_err(|error| error.to_string())? })
    }

    /// Does `act` on the engine's runtime, which the gateway's connections live on.
    pub fn run<T, F>(&self, act: impl FnOnce(Arc<RemoteAccess>) -> F + Send + 'static) -> Pending<Result<T, Error>>
    where
        T: Send + 'static,
        F: Future<Output = Result<T, RemoteError>> + Send,
    {
        let remote = self.clone();
        let done = self.runtime.spawn(async move {
            let load = || async {
                RemoteAccess::load(
                    remote.engine.clone(),
                    Install::find().port(),
                    page,
                    remote.signals.clone(),
                )
            };
            let access = remote.access.get_or_try_init(load).await?.clone();
            act(access).await
        });

        Box::pin(async move {
            done.await
                .map_err(|error| Error::Unreachable(error.to_string()))?
                .map_err(|error| Error::Refused {
                    status: 500,
                    code: "remote_access".into(),
                    message: error.to_string(),
                })
        })
    }
}
