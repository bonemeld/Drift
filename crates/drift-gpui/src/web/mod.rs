//! The window's host in a browser or the phone app: the engine is on another computer, reached through whoever served
//! the page, which is also where preferences and files go through.

pub mod editor;
pub mod files;
pub mod transport;

use std::borrow::Cow;

use gpui_kit::{AnyElement, App, Context, Rgba, Window, WindowOptions};

use crate::app::Shell;
use crate::design::color;
use crate::engine::Client;
use crate::prefs::Prefs;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// The browser, or the phone, has the window's buttons.
pub const FRAMELESS: bool = false;
const FONTS: [&[u8]; 8] = [
    include_bytes!("../../fonts/inter-400-normal.ttf"),
    include_bytes!("../../fonts/inter-400-italic.ttf"),
    include_bytes!("../../fonts/inter-500-normal.ttf"),
    include_bytes!("../../fonts/inter-600-normal.ttf"),
    include_bytes!("../../fonts/inter-700-normal.ttf"),
    include_bytes!("../../fonts/cascadia-code-400-normal.ttf"),
    include_bytes!("../../fonts/cascadia-code-600-normal.ttf"),
    // What GPUI draws text of no named font in here; without it such text stops the app.
    include_bytes!("../../fonts/ibm-plex-sans-400-normal.ttf"),
];

pub struct Host {
    /// Whoever serves the page keeps it up to date.
    pub installed: bool,
}

pub struct Started;

#[expect(clippy::unnecessary_wraps, reason = "a desktop finds another Drift running")]
pub fn start() -> Option<(Client, crate::Args, Started)> {
    gpui_kit::platform::web_init();
    let args = crate::Args {
        data_dir: "/".into(),
        app_accounts: false,
        session: None,
        prompt: None,
        theme: String::new(),
        at: None,
        snapshot: None,
        #[cfg(feature = "snapshot")]
        stage: None,
        wait: 0,
    };
    Some((Client::new(transport::Origin), args, Started))
}

pub fn application() -> gpui_kit::Application {
    gpui_kit::platform::single_threaded_web()
}

impl Started {
    pub fn prepare(&self, cx: &mut App) {
        let fonts = FONTS.map(Cow::Borrowed).to_vec();
        if let Err(error) = cx.text_system().add_fonts(fonts) {
            eprintln!("drift: fonts not loaded: {error}");
        }
    }

    pub fn window(&self, _: &crate::Args, _: &Prefs, _: &App) -> WindowOptions {
        WindowOptions::default()
    }

    pub fn host(&self, _: &mut Context<Shell>) -> Host {
        Host { installed: false }
    }

    pub fn follow(self, _: &crate::Args, _: &mut Shell, _: &mut Window, cx: &mut Context<Shell>) {
        restyled(cx);
    }
}

impl Shell {
    /// Another device asks to connect only where the engine is.
    pub fn render_request(&self, _: &mut Context<Self>) -> Option<AnyElement> {
        None
    }

    pub fn render_update(&self, _: &Context<Self>) -> Option<AnyElement> {
        None
    }
}

/// Colours what the browser draws around the page as the theme is.
pub fn restyled(_: &App) {
    let tone = Rgba::from(color::bg());
    let part = |part: f32| (part * 255.).round() as u8;
    let shade = format!("#{:02x}{:02x}{:02x}", part(tone.r), part(tone.g), part(tone.b));
    let Some(document) = web_sys::window().and_then(|window| window.document()) else {
        return;
    };
    if let Some(body) = document.body() {
        body.style().set_property("background", &shade).ok();
    }
    if let Ok(Some(bar)) = document.query_selector("meta[name=theme-color]") {
        bar.set_attribute("content", &shade).ok();
    }
}
