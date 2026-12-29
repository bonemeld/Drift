//! The window's host on a desktop: a process of its own with the engine linked in, which opens once per data folder,
//! lets other devices in, keeps itself up to date and has its icon on the taskbar.

pub mod computers;
pub mod editor;
mod far;
pub mod files;
mod fonts;
mod frame;
mod install;
mod instance;
mod legacy;
mod linking;
mod local;
pub mod microphone;
mod remote;
mod reopen;
pub mod sound;
mod taskbar;
mod update;

pub use fonts::installed as fonts;
pub use frame::{framed, heading, notify, tabs, unnotify};
pub use linking::Linking;
pub use remote::Remote;
pub use update::{Offer, VERSION};

use drift_remote::Signal;
use gpui_kit::{
    AnyElement, AnyWindowHandle, App, Bounds, Context, SharedString, TitlebarOptions, Window, WindowBounds,
    WindowOptions, size,
};
use tokio::sync::mpsc::UnboundedReceiver;

use crate::app::Shell;
use crate::engine::Client;
use crate::prefs::Prefs;
use crate::startup;
use install::Install;
pub use install::LIVE;
use instance::Launch;
use local::Local;

/// The system draws no title bar, so the header has the window's buttons.
pub const FRAMELESS: bool = true;

/// Settings has what this copy does about updates.
pub const UPDATES: bool = true;
/// The window's first size, whatever the zoom.
const WINDOW: gpui_kit::Size<gpui_kit::Pixels> = gpui_kit::Size {
    width: gpui_kit::px(1280.),
    height: gpui_kit::px(820.),
};

/// What the window keeps of its host.
pub struct Host {
    pub remote: Remote,
    pub linking: Linking,
    /// This is the installed app, which can update itself.
    pub installed: bool,
    /// A newer version, once one is found.
    pub update: Option<Offer>,
    pub switching: frame::Switching,
}

/// What a started process hands its window.
pub struct Started {
    remote: Remote,
    signals: UnboundedReceiver<Signal>,
    again: UnboundedReceiver<()>,
    /// Who notifications come from.
    identity: &'static str,
    installed: bool,
}

/// Opens the engine on the data folder `args` names, unless a Drift already has it open.
pub fn start() -> Option<(Client, crate::Args, Started)> {
    if reopen::watched() {
        return None;
    }
    // reqwest is built without a bundled TLS provider so the engine can share its host's.
    let _ = rustls::crypto::ring::default_provider().install_default();
    let install = Install::find();
    let (identity, installed, live) = (install.identity(), install.installed, install.live);
    let args = crate::parse(install.data_dir, live).unwrap_or_else(|message| {
        eprintln!("drift: {message}");
        std::process::exit(2);
    });
    crate::i18n::speak(Prefs::load(&args.data_dir, None).language.as_deref());
    // Two engines on one `drift.db` would both think they own it.
    let again = match instance::launch(&args.data_dir, live) {
        Launch::First(again) => again,
        Launch::Again => return None,
        Launch::Older => {
            alert(crate::i18n::t("drift.start.older"));
            return None;
        }
    };
    if args.snapshot.is_none() {
        reopen::after_a_crash();
    }
    let left = match live {
        true => legacy::web_folder(identity).map(|web| legacy::carry_over(&args.data_dir, &web)),
        false => None,
    };
    let local = Local::open(&args.data_dir, args.app_accounts, left.unwrap_or_default()).unwrap_or_else(|error| {
        let error = error.to_string();
        alert(&crate::i18n::t_with("drift.start.failed", &[("error", &error)]));
        std::process::exit(1);
    });
    startup::mark("engine open");
    let (remote, signals) = local.remote();
    computers::start(&args.data_dir, &remote);
    let started = Started {
        remote,
        signals,
        again,
        identity,
        installed,
    };
    Some((Client::new(local), args, started))
}

/// Says `text` where there is no window of Drift's to say it in.
fn alert(text: &str) {
    eprintln!("drift: {text}");
    #[cfg(all(windows, not(debug_assertions)))]
    // SAFETY: both strings outlive the call, which returns once the box is closed.
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{MB_ICONWARNING, MessageBoxW};
        MessageBoxW(
            None,
            &windows::core::HSTRING::from(text),
            windows::core::w!("Drift"),
            MB_ICONWARNING,
        );
    }
}

pub fn application() -> gpui_kit::Application {
    gpui_kit::application()
}

/// A window of Drift's, which draws its own title bar.
fn window_options(title: impl Into<SharedString>, bounds: Option<WindowBounds>) -> WindowOptions {
    WindowOptions {
        titlebar: Some(TitlebarOptions {
            title: Some(title.into()),
            appears_transparent: true,
            traffic_light_position: None,
        }),
        window_bounds: bounds,
        window_min_size: Some(size(
            gpui_kit::px(crate::placement::LEAST.0),
            gpui_kit::px(crate::placement::LEAST.1),
        )),
        ..Default::default()
    }
}

impl Started {
    /// Names the app to its system, and closes what it keeps open when it quits.
    pub fn prepare(&self, cx: &mut App) {
        cx.set_app_identity(self.identity, "Drift");
        let closing = self.remote.clone();
        cx.on_app_quit(move |_| {
            closing.close();
            async {}
        })
        .detach();
    }

    /// How the window opens: where it was left, or in the middle of the screen.
    pub fn window(&self, args: &crate::Args, prefs: &Prefs, cx: &App) -> WindowOptions {
        let placed = prefs
            .window
            .as_ref()
            .filter(|_| args.snapshot.is_none())
            .and_then(|saved| crate::placement::restored(saved, cx));
        let (placed, screen) = placed.unzip();
        // A snapshot keeps its size whatever the screen is, so every snapshot shows as much.
        let placed = placed.unwrap_or_else(|| {
            WindowBounds::Windowed(match args.snapshot {
                Some(_) => Bounds::new(Default::default(), WINDOW),
                None => Bounds::centered(None, WINDOW, cx),
            })
        });
        let options = window_options("Drift", Some(placed));
        WindowOptions {
            display_id: screen,
            window_min_size: options.window_min_size.filter(|_| args.size.is_none()),
            // A snapshot is drawn from a window that never shows, so taking one disturbs nobody's screen.
            show: args.snapshot.is_none(),
            focus: args.snapshot.is_none(),
            ..options
        }
    }

    pub fn host(&self, cx: &mut Context<Shell>) -> Host {
        Host {
            remote: self.remote.clone(),
            linking: Linking::new(cx),
            installed: self.installed,
            update: None,
            switching: frame::Switching::default(),
        }
    }

    /// Follows what the host has to say for as long as the window lives.
    pub fn follow(self, args: &crate::Args, shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
        taskbar::start(window, cx);
        if let Some((width, height)) = args.size {
            crate::design::set_touch(width < crate::phone::NARROW);
            window.resize(size(gpui_kit::px(width), gpui_kit::px(height)));
        }
        // A snapshot never takes the port, which a running Drift may be using.
        let shown = args.snapshot.is_none();
        shell.follow_remote(self.signals, shown, window, cx);
        if shown {
            shell.follow_window(window, cx);
            shell.follow_tabs(cx);
        }
        if shown && self.installed {
            shell.follow_updates(cx);
        }
        come_forward(self.again, window.window_handle(), cx);
    }
}

/// Opened a second time, Drift shows the window it has.
fn come_forward(mut again: UnboundedReceiver<()>, window: AnyWindowHandle, cx: &Context<Shell>) {
    cx.spawn(async move |_, cx| {
        while again.recv().await.is_some() {
            window.update(cx, |_, window, _| window.activate_window()).ok();
        }
    })
    .detach();
}

/// Follows the device's own way back, which a desktop has none of.
pub fn follow_back(_: bool, _: &Window, _: &App) {}

/// GPUI alone follows a finger on a desktop's screen.
pub fn panned(_: bool) {}

pub fn drawer_moves(_: f32) {}

pub fn looks_at(_: Option<gpui_kit::Bounds<gpui_kit::Pixels>>) {}

/// A desktop's window is never put to sleep.
pub fn returns() -> tokio::sync::mpsc::UnboundedReceiver<()> {
    tokio::sync::mpsc::unbounded_channel().1
}

/// The system tells the user of anything without being asked first.
pub fn notice_rows(_: &Shell, _: &mut Context<Shell>) -> Vec<AnyElement> {
    Vec::new()
}

impl Shell {
    /// What the user wants to hear of changed, which only the window itself has to know.
    #[expect(clippy::unused_self, reason = "a phone tells its app")]
    pub fn alerts_changed(&mut self, _: &mut Context<Self>) {}
}

/// Called when the look changed, for what the host draws outside the window.
pub fn restyled(cx: &App) {
    taskbar::paint(cx);
}

/// Nothing is drawn around a window of its own.
pub fn surround(_: gpui_kit::Hsla) {}
