//! Remote Access: this computer's side of using its Drift from a phone, another computer or a browser. A gateway on
//! the network, and through a tunnel when that is on, serves the engine's own API to devices this computer's user let
//! in. `drift-remote-client` is the other side.

mod auth;
mod discovery;
mod gateway;
mod interfaces;
mod manage;
mod store;
mod tls;
mod transport;
mod tunnel;

use std::borrow::Cow;
use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::http::HeaderMap;
use drift_engine::Engine;
use serde_json::{Value, json};
use tokio::sync::{Mutex as AsyncMutex, mpsc, watch};
use tokio::task::JoinHandle;

pub use auth::Prompt;
pub use interfaces::broadcasts;
pub use store::RemoteDevice;
pub use tunnel::{Phase, TunnelStatus};

use auth::Auth;
use gateway::router;
use store::Store;
use tls::Tls;
use transport::{accept_loop, local_ipv4};

const MAX_CONCURRENT_PASSWORD_CHECKS: usize = 2;
const BROWSER_KEY: &str = "remote_browser";
const TUNNEL_KEY: &str = "remote_tunnel";
const ROUTE_KEY: &str = "remote_tunnel_route";

#[derive(Debug, thiserror::Error)]
pub enum RemoteError {
    #[error("remote access is disabled")]
    Disabled,
    #[error("could not listen on port {port}: {source}")]
    Listen { port: u16, source: std::io::Error },
    #[error(transparent)]
    Database(#[from] rusqlite::Error),
    #[error(transparent)]
    Auth(#[from] auth::AuthError),
    #[error(transparent)]
    Tls(#[from] tls::TlsError),
    #[error(transparent)]
    Hashing(#[from] tokio::task::JoinError),
}

#[derive(Clone)]
struct RemoteConfig {
    enabled: bool,
    /// The browser version: its sign-in page, password sign-in, and cookie sessions.
    browser: bool,
    /// Reaching this PC from anywhere through OpenTunnel.
    tunnel: bool,
    error: Option<String>,
}

struct Running {
    shutdown: watch::Sender<bool>,
    http: JoinHandle<()>,
    /// Answers devices looking for computers nearby; `None` when another program holds the port.
    discovery: Option<JoinHandle<()>>,
    router: Router,
    tunnel: Option<tunnel::Running>,
}

/// The browser version's file at a path, `index.html` being its page.
pub type Assets = fn(&str) -> Option<Cow<'static, [u8]>>;

/// Something this computer's user should see.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Signal {
    /// What [`RemoteAccess::status`] answers changed by itself.
    Changed,
    /// The devices asking to connect changed; `asking` when one now waits for an answer.
    Requests { asking: bool },
}

pub struct RemoteAccess {
    engine: Arc<Engine>,
    /// Listened on over TCP, and over UDP to be found nearby.
    port: u16,
    api: Router,
    assets: Assets,
    store: Store,
    signals: mpsc::UnboundedSender<Signal>,
    config: Mutex<RemoteConfig>,
    auth: Mutex<Auth>,
    tls: Arc<Tls>,
    tunnel_dir: PathBuf,
    tunnel_status: Mutex<TunnelStatus>,
    /// Where phones reach this PC through the tunnel, while it is up.
    tunnel_endpoint: Mutex<Option<drift_pairing::Tunnel>>,
    password_checks: tokio::sync::Semaphore,
    running: AsyncMutex<Option<Running>>,
    transition: AsyncMutex<()>,
    auth_revision: watch::Sender<u64>,
}

#[derive(Clone, Debug)]
pub struct RemoteStatus {
    pub enabled: bool,
    pub listening: bool,
    /// What a browser on this network opens, while browser access is on.
    pub lan_url: Option<String>,
    pub browser: bool,
    pub tunnel_enabled: bool,
    pub tunnel: TunnelStatus,
    pub devices: Vec<RemoteDevice>,
    /// Where a device on this network connects when it does not find this computer nearby.
    pub addresses: Vec<String>,
    pub password_username: Option<String>,
    pub certificate_fingerprint: String,
    pub error: Option<String>,
}

impl RemoteAccess {
    /// What the engine's data folder holds; [`RemoteAccess::start`] is what listens. `signals` hears of changes.
    pub fn load(
        engine: Arc<Engine>,
        port: u16,
        assets: Assets,
        signals: mpsc::UnboundedSender<Signal>,
    ) -> Result<Arc<Self>, RemoteError> {
        let store = Store::new(engine.store.clone())?;
        let switched_on = |key| store.app_setting(key).map(|value| value.is_some());
        let config = RemoteConfig {
            enabled: store.enabled()?,
            browser: switched_on(BROWSER_KEY)?,
            tunnel: switched_on(TUNNEL_KEY)?,
            error: None,
        };
        let (auth_revision, _) = watch::channel(0);

        Ok(Arc::new(Self {
            api: drift_engine::api::router(engine.clone()),
            port,
            assets,
            signals,
            config: Mutex::new(config),
            auth: Mutex::new(Auth::load(&store)?),
            tls: Arc::new(Tls::load_or_create(&engine.data_dir.join("remote-tls"))?),
            tunnel_dir: engine.data_dir.join("opentunnel"),
            tunnel_status: Mutex::new(TunnelStatus::OFF),
            tunnel_endpoint: Mutex::new(None),
            password_checks: tokio::sync::Semaphore::new(MAX_CONCURRENT_PASSWORD_CHECKS),
            running: AsyncMutex::new(None),
            transition: AsyncMutex::new(()),
            auth_revision,
            store,
            engine,
        }))
    }

    fn store(&self) -> &Store {
        &self.store
    }

    fn changed(&self) {
        let _ = self.signals.send(Signal::Changed);
    }

    fn requests_changed(&self, asking: bool) {
        let _ = self.signals.send(Signal::Requests { asking });
    }

    fn enabled(&self) -> bool {
        self.config.lock().unwrap().enabled
    }

    fn browser_enabled(&self) -> bool {
        self.config.lock().unwrap().browser
    }

    async fn start(self: &Arc<Self>) -> Result<(), RemoteError> {
        let mut running = self.running.lock().await;
        let config = self.config.lock().unwrap().clone();
        if !config.enabled {
            return Err(RemoteError::Disabled);
        }
        if running.is_some() {
            return Ok(());
        }

        let http_listener = tokio::net::TcpListener::bind((Ipv4Addr::UNSPECIFIED, self.port))
            .await
            .map_err(|source| RemoteError::Listen {
                port: self.port,
                source,
            })?;
        let router = router(self.clone());
        let tunnel = config.tunnel.then(|| self.start_tunnel(&router)).transpose()?;
        let (shutdown, http_shutdown) = watch::channel(false);
        let discovery = discovery::start(self.announcement(), shutdown.subscribe()).await;
        let http = tokio::spawn(accept_loop(
            http_listener,
            router.clone(),
            self.tls.clone(),
            http_shutdown,
        ));

        *running = Some(Running {
            shutdown,
            http,
            discovery,
            router,
            tunnel,
        });
        self.config.lock().unwrap().error = None;

        Ok(())
    }

    /// Tells the gateway to finish, for when the whole process is about to end and take the rest with it.
    pub fn close(&self) {
        if let Ok(running) = self.running.try_lock()
            && let Some(running) = running.as_ref()
        {
            let _ = running.shutdown.send(true);
        }
    }

    async fn stop(&self) {
        let running = self.running.lock().await.take();
        let Some(mut running) = running else { return };

        let _ = running.shutdown.send(true);
        if let Some(discovery) = running.discovery.take() {
            discovery.abort();
        }
        if let Some(tunnel) = running.tunnel.take() {
            tunnel.stop().await;
        }
        if tokio::time::timeout(std::time::Duration::from_millis(500), &mut running.http)
            .await
            .is_err()
        {
            running.http.abort();
        }
        self.tunnel_changed(TunnelStatus::OFF);
    }

    /// Turns the tunnel on or off, at once while the gateway runs and otherwise when it next starts.
    async fn switch_tunnel(self: &Arc<Self>, enabled: bool) -> Result<(), RemoteError> {
        save_switch(&self.store, TUNNEL_KEY, enabled)?;
        self.config.lock().unwrap().tunnel = enabled;

        let mut running = self.running.lock().await;
        let Some(running) = running.as_mut() else {
            return Ok(());
        };
        match (enabled, running.tunnel.take()) {
            (true, Some(kept)) if !kept.is_finished() => running.tunnel = Some(kept),
            (true, _) => running.tunnel = Some(self.start_tunnel(&running.router)?),
            (false, Some(tunnel)) => {
                tunnel.stop().await;
                self.tunnel_changed(TunnelStatus::OFF);
            }
            (false, None) => {}
        }

        Ok(())
    }

    fn start_tunnel(self: &Arc<Self>, router: &Router) -> Result<tunnel::Running, RemoteError> {
        let route = match self.store.app_setting(ROUTE_KEY)? {
            Some(route) => route,
            None => {
                let route = tunnel::new_route();
                self.store.save_app_setting(ROUTE_KEY, &route)?;
                route
            }
        };

        Ok(tunnel::start(
            self.clone(),
            router.clone(),
            self.tunnel_dir.clone(),
            route,
        ))
    }

    /// Records how the tunnel is doing and tells the desktop's settings, without waking them for nothing.
    fn tunnel_changed(&self, status: TunnelStatus) {
        let mut current = self.tunnel_status.lock().unwrap();
        if *current == status {
            return;
        }
        *current = status;
        drop(current);

        self.changed();
    }

    fn set_tunnel_endpoint(&self, endpoint: Option<drift_pairing::Tunnel>) {
        *self.tunnel_endpoint.lock().unwrap() = endpoint;
    }

    fn switch_browser(&self, enabled: bool) -> Result<(), RemoteError> {
        save_switch(&self.store, BROWSER_KEY, enabled)?;
        self.config.lock().unwrap().browser = enabled;
        // A browser still open must lose its event stream now, not on its next request.
        if !enabled {
            self.invalidate_streams();
        }

        Ok(())
    }

    pub async fn status(&self) -> RemoteStatus {
        let config = self.config.lock().unwrap().clone();
        let listening = self.running.lock().await.is_some();
        let mut status = status_for(&config, listening, self.port);
        let auth = self.auth();
        status.devices = auth.devices();
        status.password_username = auth.password_username();
        drop(auth);
        status.tunnel = self.tunnel_status.lock().unwrap().clone();
        status.certificate_fingerprint = self.tls.fingerprint().to_string();
        if listening {
            let (addresses, _) = interfaces::reachable(local_ipv4());
            status.addresses = addresses.iter().map(|ip| typed(*ip, self.port)).collect();
        }

        status
    }

    /// Where a device reaches this PC now: its network addresses, the gateway's port, the tunnel while it is up, and
    /// the LAN adapter's hardware address, for Wake-on-LAN.
    fn reach(&self) -> Value {
        let (addresses, mac) = interfaces::reachable(local_ipv4());
        let tunnel = self.tunnel_endpoint.lock().unwrap().clone();

        json!({
            "addresses": addresses,
            "port": self.port,
            "tunnel": tunnel.map(|tunnel| json!({ "host": tunnel.host, "key": drift_pairing::hex(&tunnel.key) })),
            "mac": mac.map(|mac| drift_pairing::hex(&mac)),
        })
    }

    /// SHA-256 of this PC's certificate authority, the identity a device links to.
    fn authority(&self) -> [u8; 32] {
        drift_pairing::parse_fingerprint(self.tls.fingerprint()).expect("the authority's fingerprint is hex")
    }

    /// What other devices know this computer by.
    pub fn id(&self) -> String {
        drift_pairing::hex(&self.authority())
    }

    /// How this PC answers a device looking for computers nearby.
    fn announcement(&self) -> drift_pairing::Announcement {
        drift_pairing::Announcement {
            name: computer_name(),
            id: self.id(),
            port: self.port,
            api: drift_pairing::API_VERSION,
        }
    }

    fn certificate(&self) -> Vec<u8> {
        self.tls.ca_der().to_vec()
    }

    fn auth(&self) -> std::sync::MutexGuard<'_, Auth> {
        self.auth.lock().unwrap()
    }

    fn password_checks(&self) -> &tokio::sync::Semaphore {
        &self.password_checks
    }

    fn authorize(&self, headers: &HeaderMap) -> Option<(watch::Receiver<u64>, RemoteDevice)> {
        let config = self.config.lock().unwrap().clone();
        if !config.enabled {
            return None;
        }

        let token = auth::supplied_token(headers, config.browser)?;
        let device = self.auth().device(token, &self.store)?;
        Some((self.auth_changes(), device))
    }

    fn auth_changes(&self) -> watch::Receiver<u64> {
        self.auth_revision.subscribe()
    }

    fn invalidate_streams(&self) {
        let next = self.auth_revision.borrow().wrapping_add(1);
        let _ = self.auth_revision.send(next);
    }
}

/// What a person types to reach this PC: the port only when it is not the one a device assumes.
fn typed(address: Ipv4Addr, port: u16) -> String {
    match port {
        drift_pairing::PORT => address.to_string(),
        port => format!("{address}:{port}"),
    }
}

fn save_switch(store: &Store, key: &str, on: bool) -> rusqlite::Result<()> {
    if on {
        store.save_app_setting(key, "1")
    } else {
        store.delete_app_setting(key)
    }
}

fn status_for(config: &RemoteConfig, listening: bool, port: u16) -> RemoteStatus {
    let serving = config.enabled && listening;
    let lan_url = (serving && config.browser)
        .then(local_ipv4)
        .flatten()
        .map(|ip| format!("https://{ip}:{port}"));

    RemoteStatus {
        enabled: config.enabled,
        listening,
        lan_url,
        browser: config.browser,
        tunnel_enabled: config.tunnel,
        tunnel: TunnelStatus::OFF,
        devices: Vec::new(),
        addresses: Vec::new(),
        password_username: None,
        certificate_fingerprint: String::new(),
        error: config.error.clone(),
    }
}

/// This computer's name, so the Drift app can label it among several.
pub fn computer_name() -> String {
    let named = ["COMPUTERNAME", "HOSTNAME"]
        .iter()
        .find_map(|key| std::env::var(key).ok().filter(|name| !name.trim().is_empty()));

    named.or_else(host_name).unwrap_or_else(|| "Drift".into())
}

#[cfg(unix)]
fn host_name() -> Option<String> {
    let mut buffer = [0u8; 256];
    // SAFETY: the buffer's length is passed, and gethostname writes at most that many bytes.
    let result = unsafe { libc::gethostname(buffer.as_mut_ptr().cast(), buffer.len()) };
    let end = buffer.iter().position(|byte| *byte == 0)?;

    (result == 0 && end > 0).then(|| String::from_utf8_lossy(&buffer[..end]).into_owned())
}

#[cfg(not(unix))]
fn host_name() -> Option<String> {
    None
}

fn constant_time_eq(left: &[u8], right: &[u8]) -> bool {
    let mut difference = left.len() ^ right.len();

    for index in 0..left.len().max(right.len()) {
        difference |= left.get(index).copied().unwrap_or(0) as usize ^ right.get(index).copied().unwrap_or(0) as usize;
    }

    difference == 0
}

#[cfg(test)]
mod tests;
