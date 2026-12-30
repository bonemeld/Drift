//! Drift for Android: drives the Drift on your PCs, on their networks or from anywhere through OpenTunnel. The
//! WebView talks to a proxy on 127.0.0.1 that pins each PC, so no certificate warning can ever appear
//! (`docs/android.md`). The proxy and everything it knows of PCs is `drift-remote-client`, shared with the desktop.

mod native;

use std::borrow::Cow;
use std::net::Ipv4Addr;
use std::sync::Arc;

use drift_remote_client::computers::{Computers, Vault};
use drift_remote_client::{Host, Notice, pc, proxy};
use drift_types::remote::Look;
use native::Said;
use rust_embed::RustEmbed;
use tauri::Manager;
use tauri::window::Color;

#[derive(RustEmbed)]
#[folder = "../crates/drift-gpui/web/dist"]
struct Dist;

/// The phone: the UI it carries, and its name from the Kotlin plugin.
struct Phone(Arc<native::Native>);

impl Host for Phone {
    fn asset(&self, path: &str) -> Option<Cow<'static, [u8]>> {
        Dist::get(path).map(|file| file.data)
    }

    fn device_name(&self) -> String {
        self.0.device_name()
    }

    // Android answers on its main thread, which must not hold up the one that watches.
    fn notify(&self, notice: Notice) {
        let native = self.0.clone();
        tauri::async_runtime::spawn_blocking(move || native.notify(&notice));
    }

    fn withdraw(&self, tag: &str) {
        let (native, tag) = (self.0.clone(), tag.to_string());
        tauri::async_runtime::spawn_blocking(move || native.withdraw(&tag));
    }

    fn stay(&self, label: Option<&str>) -> bool {
        self.0.stay(label)
    }

    fn locks(&self) -> Option<bool> {
        self.0.locks()
    }

    fn set_lock(&self, on: bool) {
        self.0.set_lock(on);
    }

    fn clipboard(&self) -> Option<String> {
        self.0.clipboard()
    }

    fn dress(&self, look: &Look) {
        self.0.dress(look);
    }
}

/// Android's Keystore.
struct Keystore(Arc<native::Native>);

impl Vault for Keystore {
    fn seal(&self, secret: &str) -> Option<String> {
        self.0.seal(secret)
    }

    fn open(&self, sealed: &str) -> Option<String> {
        self.0.open(sealed)
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(native::plugin())
        .setup(|app| start(app))
        .run(tauri::generate_context!())
        .expect("failed to run Drift");
}

/// Starts the proxy on a free loopback port, then opens the WebView on it with this launch's secret.
fn start(app: &tauri::App) -> Result<(), Box<dyn std::error::Error>> {
    let data = app.path().app_data_dir()?;
    let native = app.state::<Arc<native::Native>>().inner().clone();
    let listener = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    listener.set_nonblocking(true)?;
    let port = listener.local_addr()?.port();
    let secret = pc::hex(&secret());
    let url = proxy::entry(port, &secret).parse()?;

    // The Keystore answers on this thread, so what needs it waits on another; the page's first request waits for it.
    std::thread::spawn(move || {
        let vault = Arc::new(Keystore(native.clone()));
        let computers = Computers::load(data.join("computers.json"), Some(vault));
        let phone = Arc::new(Phone(native.clone()));
        let proxy = proxy::Shared::new(computers, phone, secret, port, data.join("ui-storage.json"));
        let told = proxy.clone();
        tauri::async_runtime::spawn(async move {
            if let Ok(listener) = tokio::net::TcpListener::from_std(listener) {
                proxy::serve(listener, proxy).await;
            }
        });
        native.listen(move |said| hear(&told, said));
    });

    tauri::WebviewWindowBuilder::new(app, "main", tauri::WebviewUrl::External(url))
        // drift-dark's background, until the page draws its own.
        .background_color(Color(24, 24, 24, 255))
        .build()?;
    Ok(())
}

fn hear(proxy: &proxy::Proxy, said: Said) {
    // The watch runs on Tauri's runtime, which the phone's own threads are not on.
    let _runtime = tauri::async_runtime::handle().inner().enter();
    match said {
        Said::Hidden => proxy.hidden(),
        Said::Shown => proxy.shown(),
        Said::Handed(handed) => proxy.hand(handed),
        Said::Answered { tag, allow } => {
            let proxy = proxy.clone();
            tauri::async_runtime::spawn(async move {
                if let Err(error) = proxy.reply(&tag, allow).await {
                    eprintln!("drift: a permission was not answered: {error}");
                }
            });
        }
    }
}

fn secret() -> [u8; 32] {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).expect("the system random source works");
    bytes
}
