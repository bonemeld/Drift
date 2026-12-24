//! The window's host in a browser or the phone app: the engine is on another computer, reached through whoever served
//! the page, which is also where preferences and files go through.

pub mod computers;
pub mod editor;
pub mod files;
pub mod microphone;
pub mod sound;
pub mod transport;

use std::borrow::Cow;
use std::cell::Cell;

use gpui_kit::{AnyElement, App, Context, Rgba, Window, WindowOptions};
use tokio::sync::mpsc::unbounded_channel;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast as _, JsValue};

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

/// None at the phone app's page of computers, which is all of its page.
pub fn start() -> Option<(Client, crate::Args, Started)> {
    gpui_kit::platform::web_init();
    if let Some(problem) = transport::at_computers() {
        computers::open(problem);
        return None;
    }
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
        size: None,
        wait: 0,
    };
    Some((Client::new(transport::Origin), args, Started))
}

pub fn application() -> gpui_kit::Application {
    gpui_kit::platform::single_threaded_web()
}

/// Gives the window its fonts, and says whether fingers use it.
fn prepare(cx: &mut App) {
    let fonts = FONTS.map(Cow::Borrowed).to_vec();
    let coarse = web_sys::window().and_then(|window| window.match_media("(pointer: coarse)").ok()?);
    crate::design::set_touch(coarse.is_some_and(|coarse| coarse.matches()));
    if let Err(error) = cx.text_system().add_fonts(fonts) {
        eprintln!("drift: fonts not loaded: {error}");
    }
}

impl Started {
    pub fn prepare(&self, cx: &mut App) {
        prepare(cx);
    }

    pub fn window(&self, _: &crate::Args, _: &Prefs, _: &App) -> WindowOptions {
        WindowOptions::default()
    }

    pub fn host(&self, _: &mut Context<Shell>) -> Host {
        Host { installed: false }
    }

    pub fn follow(self, _: &crate::Args, _: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
        hear_back(window, cx);
        restyled(cx);
        quiet(window);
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

thread_local! {
    static WAY_BACK: Cell<WayBack> = const { Cell::new(WayBack::None) };
}

/// The page's history has one entry of Drift's own while there is something to go back from, which the browser's
/// button, or the phone's, takes.
#[derive(Clone, Copy, PartialEq)]
enum WayBack {
    None,
    Kept,
    /// Being taken by Drift itself, as what it was for has closed.
    Leaving,
}

pub fn follow_back(deep: bool, _: &Window, _: &App) {
    let Some(history) = web_sys::window().and_then(|window| window.history().ok()) else {
        return;
    };
    match (deep, WAY_BACK.get()) {
        (true, WayBack::None) if history.push_state(&JsValue::NULL, "").is_ok() => WAY_BACK.set(WayBack::Kept),
        (false, WayBack::Kept) if history.back().is_ok() => WAY_BACK.set(WayBack::Leaving),
        _ => {}
    }
}

/// Goes back in the window each time the device does.
fn hear_back(window: &Window, cx: &Context<Shell>) {
    let (said, mut heard) = unbounded_channel();
    let listen = Closure::<dyn FnMut()>::new(move || {
        said.send(()).ok();
    });
    if let Some(page) = web_sys::window() {
        page.add_event_listener_with_callback("popstate", listen.as_ref().unchecked_ref())
            .ok();
    }
    // The page keeps it for as long as it is open.
    listen.into_js_value();
    cx.spawn_in(window, async move |this, cx| {
        while heard.recv().await.is_some() {
            if WAY_BACK.replace(WayBack::None) == WayBack::Kept {
                this.update_in(cx, |shell, window, cx| shell.back(window, cx)).ok();
            }
            this.update(cx, |_, cx| cx.notify()).ok();
        }
    })
    .detach();
}

/// Keeps the keyboard down until something is typed into: a tap while the page was loading brings it up.
fn quiet(window: &Window) {
    if crate::design::touch() {
        window.dismiss_virtual_keyboard();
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
