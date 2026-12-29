//! The window's host in a browser or the phone app: the engine is on another computer, reached through whoever served
//! the page, which is also where preferences and files go through.

pub mod computers;
pub mod editor;
pub mod files;
mod fonts;
pub mod microphone;
mod phone;
pub mod sound;
mod touch;
pub mod transport;
mod typing;

use std::borrow::Cow;
use std::cell::Cell;
use std::rc::Rc;

use drift_types::remote::Device;
use gpui_kit::web::{CanvasFontFallback, WebBackendPreference, WebPlatform};
use gpui_kit::{
    AnyElement, App, Context, Entity, FontWeight, Hsla, IntoElement as _, ParentElement as _, Rgba, Styled as _,
    Window, WindowOptions, div,
};
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast as _, JsValue};

use crate::app::Shell;
use crate::design::{color, text_px};
use crate::engine::Client;
use crate::i18n::t;
use crate::prefs::Prefs;

pub use phone::{lock_row, notice_rows, notify, unnotify};
pub use touch::{drawer_moves, looks_at, panned};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// The browser, or the phone, has the window's buttons.
pub const FRAMELESS: bool = false;

/// Whoever serves the page keeps it up to date, so Settings has nothing about updates.
pub const UPDATES: bool = false;
const FONTS: [&[u8]; 8] = [
    include_bytes!("../../fonts/inter-400-normal.ttf"),
    include_bytes!("../../fonts/inter-400-italic.ttf"),
    include_bytes!("../../fonts/inter-500-normal.ttf"),
    include_bytes!("../../fonts/inter-600-normal.ttf"),
    include_bytes!("../../fonts/inter-700-normal.ttf"),
    include_bytes!("../../fonts/drift-code-400-normal.ttf"),
    include_bytes!("../../fonts/drift-code-600-normal.ttf"),
    // What GPUI draws text of no named font in here; without it such text stops the app.
    include_bytes!("../../fonts/ibm-plex-sans-400-normal.ttf"),
];

pub struct Host {
    /// Whoever serves the page keeps it up to date.
    pub installed: bool,
    /// What the phone app does of its own, once it said.
    pub device: Option<Device>,
}

pub struct Started;

/// None at the phone app's page of computers, which is all of its page.
pub fn start() -> Option<(Client, crate::Args, Started)> {
    gpui_kit::platform::web_init();
    if let Some(problem) = transport::at_computers() {
        computers::open(problem);
        return None;
    }
    Some((Client::new(transport::Origin), crate::Args::new("/".into()), Started))
}

pub fn application() -> gpui_kit::Application {
    // The device's own fonts draw emoji, Chinese, Japanese and Korean, which would be most of the download.
    let platform = WebPlatform::new_with_backend_and_font_fallback(
        false,
        WebBackendPreference::Auto,
        CanvasFontFallback::EmojiAndCjk,
    );
    gpui_kit::Application::with_platform(Rc::new(platform))
}

/// Gives the window its fonts, and says whether fingers use it.
fn prepare(cx: &mut App) {
    let fonts = FONTS.map(Cow::Borrowed).to_vec();
    let coarse = web_sys::window().and_then(|window| window.match_media("(pointer: coarse)").ok()?);
    crate::design::set_touch(coarse.is_some_and(|coarse| coarse.matches()));
    if let Err(error) = cx.text_system().add_fonts(fonts) {
        eprintln!("drift: fonts not loaded: {error}");
    }
    fonts::follow(cx);
}

impl Started {
    pub fn prepare(&self, cx: &mut App) {
        prepare(cx);
    }

    pub fn window(&self, _: &crate::Args, _: &Prefs, _: &App) -> WindowOptions {
        WindowOptions::default()
    }

    pub fn host(&self, _: &mut Context<Shell>) -> Host {
        Host {
            installed: false,
            device: None,
        }
    }

    pub fn follow(self, _: &crate::Args, shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
        hear_back(window, cx);
        hear_files(window, cx);
        quiet(window);
        touch::follow(window, cx);
        typing::follow();
        phone::follow(shell, window, cx);
    }
}

/// One Drift to a page.
pub fn framed(shell: Entity<Shell>, _: &crate::Args, _: &mut Window, _: &mut App) -> Entity<Shell> {
    shell
}

/// A page may not ask which fonts there are.
pub fn fonts() -> Vec<crate::settings::fonts::Font> {
    Vec::new()
}

/// The sidebar's heading.
pub fn heading(_: &Shell, _: &mut Context<Shell>) -> AnyElement {
    div()
        .flex_1()
        .text_size(text_px(12.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(color::ink_faint())
        .child(t("drift.sidebar.workspaces"))
        .into_any_element()
}

pub fn tabs(_: &Shell, _: &mut Context<Shell>) -> Option<AnyElement> {
    None
}

impl Host {
    /// The engine is never on the page's own device, as far as the page can tell.
    pub fn elsewhere(&self) -> bool {
        true
    }
}

#[expect(clippy::unused_self, reason = "a desktop has other computers to show")]
impl Shell {
    pub fn step_computer(&mut self, _: isize, _: &mut Context<Self>) {}

    pub fn nth_computer(&mut self, _: usize, _: &mut Context<Self>) -> bool {
        false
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
    static SURROUND: Cell<Option<Hsla>> = const { Cell::new(None) };
    static WAY_BACK: Cell<WayBack> = const { Cell::new(WayBack::None) };
    /// Whether there is something to go back from, for the phone app, which asks.
    static DEEP: Cell<bool> = const { Cell::new(false) };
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
    DEEP.set(deep);
    if transport::in_app() {
        return;
    }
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
    // The page keeps either for as long as it is open.
    if transport::in_app() {
        let asked = Closure::<dyn FnMut() -> bool>::new(move || {
            let deep = DEEP.get();
            if deep {
                said.send(()).ok();
            }
            deep
        });
        js_sys::Reflect::set(&js_sys::global(), &"driftBack".into(), &asked.into_js_value()).ok();
    } else if let Some(page) = web_sys::window() {
        let popped = Closure::<dyn FnMut()>::new(move || {
            if WAY_BACK.replace(WayBack::None) == WayBack::Kept {
                said.send(()).ok();
            }
        });
        page.add_event_listener_with_callback("popstate", popped.into_js_value().unchecked_ref())
            .ok();
    }
    cx.spawn_in(window, async move |this, cx| {
        while heard.recv().await.is_some() {
            this.update_in(cx, |shell, window, cx| {
                shell.back(window, cx);
                cx.notify();
            })
            .ok();
        }
    })
    .detach();
}

/// Puts files dropped on the page, or pasted into it, with the prompt.
fn hear_files(window: &Window, cx: &Context<Shell>) {
    let (given, mut heard) = unbounded_channel();
    files::hear_given(given);
    cx.spawn_in(window, async move |this, cx| {
        while let Some(files) = heard.recv().await {
            this.update(cx, |shell, cx| shell.attach(gpui_kit::Task::ready(files), cx))
                .ok();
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

pub fn restyled(_: &App) {}

/// Milliseconds out of sight after which the socket may be dead without saying so.
const AWAY: f64 = 5000.;

/// Says each time the page is seen again after a while out of sight.
pub fn returns() -> UnboundedReceiver<()> {
    let (seen, returned) = unbounded_channel();
    let Some(document) = web_sys::window().and_then(|window| window.document()) else {
        return returned;
    };
    let (page, left) = (document.clone(), Cell::new(None));
    let changed = Closure::<dyn Fn()>::new(move || match page.hidden() {
        true => left.set(Some(js_sys::Date::now())),
        false => {
            if left.take().is_some_and(|left: f64| js_sys::Date::now() - left >= AWAY) {
                seen.send(()).ok();
            }
        }
    });
    let hear = changed.into_js_value();
    document
        .add_event_listener_with_callback("visibilitychange", hear.unchecked_ref())
        .ok();
    returned
}

/// Tells the browser which language the page is in.
pub fn spoken(tag: &str) {
    let page = web_sys::window().and_then(|window| window.document()?.document_element());
    if let Some(page) = page {
        page.set_attribute("lang", tag).ok();
    }
}

/// Colours what is drawn around the page as its own edge is.
pub fn surround(tone: Hsla) {
    if SURROUND.replace(Some(tone)) == Some(tone) {
        return;
    }
    let tone = Rgba::from(tone);
    let part = |part: f32| (part * 255.).round() as u8;
    let shade = format!("#{:02x}{:02x}{:02x}", part(tone.r), part(tone.g), part(tone.b));
    let Some(document) = web_sys::window().and_then(|window| window.document()) else {
        return;
    };
    phone::dress(&shade, tone.r + tone.g + tone.b > 1.5);
    if let Some(body) = document.body() {
        body.style().set_property("background", &shade).ok();
    }
    if let Ok(Some(bar)) = document.query_selector("meta[name=theme-color]") {
        bar.set_attribute("content", &shade).ok();
    }
}
