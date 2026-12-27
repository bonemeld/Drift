//! The conversation's browser beside the chat: its tabs, an address bar, a dialog the page holds, and the page
//! itself as the engine streams it, which clicks, scrolling and typing here drive.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use drift_types::browser::{
    BrowserRecord, BrowserState, Frame, KeyInput, Kind, MouseInput, Notice, PageRecord, PaneFile, ViewInput,
};
use gpui_kit::component::input::{Input, InputEvent, InputState, SelectAll};
use gpui_kit::{
    AnyElement, App, AppContext as _, Bounds, ClickEvent, ClipboardEntry, ClipboardItem, Context, CursorStyle, Entity,
    ExternalPaths, FocusHandle, Focusable as _, Image, ImageFormat, InteractiveElement as _, IntoElement, KeyDownEvent,
    KeyUpEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement as _, Pixels, Point, Render,
    RenderImage, ScrollDelta, ScrollEvent, SharedString, StatefulInteractiveElement as _, Styled as _, Subscription,
    Task, Window, canvas, div, img, prelude::FluentBuilder as _, svg,
};
use tokio::sync::mpsc::UnboundedSender;

use crate::app::Shell;
use crate::browser_keys::{dom_key, modifier_bits, typed};
use crate::design::{color, control, corner_px, icon_px, motion, px, reach, text_px, type_};
use crate::engine::ViewOut;
use crate::i18n::{t, t_with};

/// How long the pane waits for a resize to settle before the page is laid out again.
const FIT_DELAY: Duration = Duration::from_millis(150);
/// A tab that comes sooner than this shows no loading bar.
const BLINK: Duration = Duration::from_millis(150);
pub const WIDTH: f32 = 760.;
const NARROWEST: f32 = 360.;
const WIDEST: f32 = 2000.;
/// The most the files of one drop come to.
const PANE_FILES: usize = 25 * 1024 * 1024;

/// Each conversation's browser as the engine last said, and the pane watching the open one.
#[derive(Default)]
pub struct Browsers {
    records: HashMap<String, BrowserRecord>,
    /// When each conversation's last browser started, once it ended, so a stale record never brings it back.
    ended: HashMap<String, i64>,
    /// Conversations whose pane the user hid; their browser keeps running.
    collapsed: HashSet<String>,
    /// The browser start each pane last opened for, so only a new browser opens it again.
    opened_for: HashMap<String, i64>,
    pane: Option<Pane>,
    /// An address to show once the conversation's pane opens.
    pending: Option<(String, String)>,
}

/// The page as last drawn: the picture and the size in CSS pixels it shows.
struct Shown {
    image: Arc<RenderImage>,
    page: String,
    width: f32,
    height: f32,
}

struct Pane {
    session: String,
    inputs: UnboundedSender<ViewInput>,
    shown: Option<Shown>,
    cursor: CursorStyle,
    /// Where the page's area was last laid out, for mapping the pointer onto the page.
    area: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// The size last asked of the page, and the wait before asking for a new one.
    fitted: Option<(f32, f32)>,
    fitting: Option<Task<()>>,
    focus: FocusHandle,
    address: Entity<InputState>,
    answer: Entity<InputState>,
    _watching: Task<()>,
    _typing: Vec<Subscription>,
}

/// The browser's edge, being dragged.
pub struct ResizeBrowser;

impl Render for ResizeBrowser {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        gpui_kit::Empty
    }
}

pub fn saved_width(saved: Option<f32>) -> f32 {
    saved.map_or(WIDTH, |width| width.clamp(NARROWEST, WIDEST))
}

fn active_page(record: &BrowserRecord) -> Option<&PageRecord> {
    record.pages.iter().find(|page| page.active).or(record.pages.last())
}

/// A short name for a tab: its title, else its host, else the address.
fn tab_label(page: &PageRecord) -> String {
    if !page.title.trim().is_empty() {
        return page.title.clone();
    }
    let host = page
        .url
        .split_once("://")
        .map(|(_, rest)| rest.split('/').next().unwrap_or(rest));
    host.filter(|host| !host.is_empty()).unwrap_or(&page.url).to_string()
}

fn cursor_style(css: &str) -> CursorStyle {
    match css {
        "pointer" => CursorStyle::PointingHand,
        "text" => CursorStyle::IBeam,
        "crosshair" => CursorStyle::Crosshair,
        "grab" => CursorStyle::OpenHand,
        "grabbing" => CursorStyle::ClosedHand,
        "not-allowed" | "no-drop" => CursorStyle::OperationNotAllowed,
        "col-resize" | "ew-resize" | "e-resize" | "w-resize" => CursorStyle::ResizeLeftRight,
        "row-resize" | "ns-resize" | "n-resize" | "s-resize" => CursorStyle::ResizeUpDown,
        _ => CursorStyle::Arrow,
    }
}

fn button_name(button: MouseButton) -> &'static str {
    match button {
        MouseButton::Right => "right",
        MouseButton::Middle => "middle",
        _ => "left",
    }
}

/// Where the page's picture sits in its area: as large as fits, centred.
fn picture_bounds(area: Bounds<Pixels>, width: f32, height: f32) -> Bounds<Pixels> {
    let scale = (f32::from(area.size.width) / width.max(1.)).min(f32::from(area.size.height) / height.max(1.));
    let size = gpui_kit::size(gpui_kit::px(width * scale), gpui_kit::px(height * scale));
    let origin = area.origin
        + gpui_kit::point(
            (area.size.width - size.width) / 2.,
            (area.size.height - size.height) / 2.,
        );
    Bounds { origin, size }
}

impl Pane {
    /// A point of the window as the page's CSS pixels; `None` until a picture is shown.
    fn page_point(&self, at: Point<Pixels>) -> Option<(f64, f64)> {
        let shown = self.shown.as_ref()?;
        let picture = picture_bounds(self.area.get()?, shown.width, shown.height);
        let x = f32::from(at.x - picture.origin.x) / f32::from(picture.size.width).max(1.) * shown.width;
        let y = f32::from(at.y - picture.origin.y) / f32::from(picture.size.height).max(1.) * shown.height;
        Some((f64::from(x.round()), f64::from(y.round())))
    }

    fn send(&self, input: ViewInput) {
        let _ = self.inputs.send(input);
    }

    fn mouse(&self, event: &str, at: Point<Pixels>, details: MouseDetails) {
        let Some((x, y)) = self.page_point(at) else {
            return;
        };
        self.send(ViewInput::Mouse(MouseInput {
            event: event.into(),
            x,
            y,
            button: details.button.map(|button| button_name(button).into()),
            click_count: details.clicks,
            delta_x: details.delta.map(|delta| delta.0),
            delta_y: details.delta.map(|delta| delta.1),
            modifiers: details.modifiers,
            buttons: details.held,
        }));
    }
}

#[derive(Default)]
struct MouseDetails {
    button: Option<MouseButton>,
    clicks: Option<u32>,
    delta: Option<(f64, f64)>,
    modifiers: u8,
    held: u8,
}

impl Shell {
    /// Keeps a conversation's browser, or drops it once it has stopped; a new browser opens its pane.
    pub fn put_browser(&mut self, record: BrowserRecord, cx: &mut Context<Self>) {
        let browsers = &mut self.browsers;
        let session = record.session_id.clone();
        if record.state == BrowserState::Stopped {
            browsers.ended.insert(session.clone(), record.started_at);
            browsers.records.remove(&session);
            return cx.notify();
        }
        if browsers
            .ended
            .get(&session)
            .is_some_and(|ended| *ended >= record.started_at)
        {
            return;
        }
        if browsers.opened_for.insert(session.clone(), record.started_at) != Some(record.started_at) {
            browsers.collapsed.remove(&session);
        }
        browsers.records.insert(session, record);
        cx.notify();
    }

    /// Reads the conversation's browser, as opening it needs.
    pub fn read_browser(&mut self, session_id: String, cx: &mut Context<Self>) {
        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            let Ok(record) = client.browser(&session_id).await else {
                return;
            };
            this.update(cx, |this, cx| match record {
                Some(record) => this.put_browser(record, cx),
                None => {
                    this.browsers.records.remove(&session_id);
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// Whether `session` has a browser, its pane shown or not.
    pub fn browses(&self, session: &str) -> bool {
        self.browsers.records.contains_key(session)
    }

    /// The header's globe and its shortcut: opens a browser for the conversation, then shows or hides its pane.
    pub fn toggle_browser(&mut self, cx: &mut Context<Self>) {
        let Some(session) = self.open_session(cx) else {
            return;
        };
        if self.browsers.records.contains_key(&session) {
            let collapsed = &mut self.browsers.collapsed;
            if !collapsed.remove(&session) {
                collapsed.insert(session);
            }
            return cx.notify();
        }
        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            let started = client.start_browser(&session).await;
            this.update(cx, |this, cx| match started {
                Ok(record) => this.put_browser(record, cx),
                Err(error) => this.fail_with(format!("{}: {error}", t("drift.browser.startFailed")), cx),
            })
            .ok();
        })
        .detach();
    }

    fn stop_browser(&mut self, session: String, cx: &mut Context<Self>) {
        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            if let Err(error) = client.stop_browser(&session).await {
                let said = format!("{}: {error}", t("drift.browser.stopFailed"));
                this.update(cx, |this, cx| this.fail_with(said, cx)).ok();
            }
        })
        .detach();
    }

    /// The conversation whose browser the pane shows: the open one, when it has one running and it is not hidden.
    fn shown_browser(&self, cx: &App) -> Option<String> {
        let session = self.transcript.read(cx).session_id()?;
        (self.browsers.records.contains_key(session) && !self.browsers.collapsed.contains(session))
            .then(|| session.to_string())
    }

    /// Opens the pane on the browser it should show, or closes it; a pane for another conversation starts afresh.
    pub fn sync_browser(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let shown = self.shown_browser(cx);
        if self.browsers.pane.as_ref().map(|pane| &pane.session) == shown.as_ref() {
            return;
        }
        self.browsers.pane = shown.and_then(|session| self.watch_browser(session, window, cx));
    }

    fn watch_browser(&mut self, session: String, window: &mut Window, cx: &mut Context<Self>) -> Option<Pane> {
        let view = self.client.browser_view(&session)?;
        let mut out = view.out;
        let renderer = cx.svg_renderer();
        let watched = session.clone();
        let watching = cx.spawn(async move |this, cx| {
            while let Some(sent) = out.recv().await {
                let applied = match sent {
                    ViewOut::Frame(frame) => {
                        let renderer = renderer.clone();
                        let decoded = cx
                            .background_executor()
                            .spawn(async move { decode(frame, renderer) })
                            .await;
                        this.update(cx, |this, cx| this.show_frame(&watched, decoded, cx))
                    }
                    ViewOut::Notice(notice) => this.update(cx, |this, cx| this.browser_notice(&watched, notice, cx)),
                };
                if applied.is_err() {
                    break;
                }
            }
        });
        let address = cx.new(|cx| InputState::new(window, cx));
        let answer = cx.new(|cx| InputState::new(window, cx));
        let going = cx.subscribe_in(&address, window, |shell, address, event: &InputEvent, window, cx| {
            if let InputEvent::Focus = event {
                // The click that brought the focus puts the caret down after this.
                window.defer(cx, |window, cx| window.dispatch_action(Box::new(SelectAll), cx));
            }
            if let InputEvent::PressEnter { .. } = event {
                let url = address.read(cx).value().trim().to_string();
                if !url.is_empty() {
                    shell.browser_send(ViewInput::Navigate { url });
                }
                shell.focus_page(window, cx);
            }
        });
        if let Some((_, url)) = self.browsers.pending.take_if(|(waiting, _)| *waiting == session) {
            let _ = view.inputs.send(ViewInput::Navigate { url });
        }
        Some(Pane {
            session,
            inputs: view.inputs,
            shown: None,
            cursor: CursorStyle::Arrow,
            area: Rc::default(),
            fitted: None,
            fitting: None,
            focus: cx.focus_handle(),
            address,
            answer,
            _watching: watching,
            _typing: vec![going],
        })
    }

    fn show_frame(&mut self, session: &str, decoded: Option<Shown>, cx: &mut Context<Self>) {
        let (Some(pane), Some(decoded)) = (self.browsers.pane.as_mut(), decoded) else {
            return;
        };
        if pane.session != session {
            return;
        }
        if let Some(old) = pane.shown.replace(decoded) {
            cx.defer(move |cx| cx.drop_image(old.image, None));
        }
        cx.notify();
    }

    fn browser_notice(&mut self, session: &str, notice: Notice, cx: &mut Context<Self>) {
        let Some(pane) = self.browsers.pane.as_mut().filter(|pane| pane.session == session) else {
            return;
        };
        match notice {
            Notice::Cursor { cursor } => pane.cursor = cursor_style(&cursor),
            // The browser's clipboard is its own, so what the user copied there is put on theirs.
            Notice::Copied { text } => cx.write_to_clipboard(ClipboardItem::new_string(text)),
        }
        cx.notify();
    }

    fn browser_send(&self, input: ViewInput) {
        if let Some(pane) = &self.browsers.pane {
            pane.send(input);
        }
    }

    fn focus_page(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(pane) = &self.browsers.pane {
            window.focus(&pane.focus, cx);
        }
        cx.notify();
    }

    /// Asks the page to lay itself out at the area's size once a resize has settled.
    fn fit_browser(&mut self, cx: &mut Context<Self>) {
        let Some(pane) = self.browsers.pane.as_mut() else {
            return;
        };
        let Some(area) = pane.area.get() else {
            return;
        };
        let size = (f32::from(area.size.width).round(), f32::from(area.size.height).round());
        if pane.fitted == Some(size) || size.0 < 1. || size.1 < 1. {
            return;
        }
        pane.fitted = Some(size);
        pane.fitting = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(FIT_DELAY).await;
            this.update(cx, |this, _| {
                this.browser_send(ViewInput::Fit {
                    width: f64::from(size.0),
                    height: f64::from(size.1),
                })
            })
            .ok();
        }));
    }

    /// Shows `url` in the conversation's browser, starting one when it has none.
    pub fn browse_to(&mut self, url: String, cx: &mut Context<Self>) {
        let Some(session) = self.open_session(cx) else {
            return;
        };
        self.browsers.collapsed.remove(&session);
        if let Some(pane) = self.browsers.pane.as_ref().filter(|pane| pane.session == session) {
            pane.send(ViewInput::Navigate { url });
            return cx.notify();
        }
        self.browsers.pending = Some((session.clone(), url));
        if self.browsers.records.contains_key(&session) {
            return cx.notify();
        }
        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            let started = client.start_browser(&session).await;
            this.update(cx, |this, cx| match started {
                Ok(record) => this.put_browser(record, cx),
                Err(error) => this.fail_with(format!("{}: {error}", t("drift.browser.startFailed")), cx),
            })
            .ok();
        })
        .detach();
    }

    pub fn browser_open(&self) -> bool {
        self.browsers.pane.is_some()
    }

    pub fn resize_browser(&mut self, width: f32, cx: &mut Context<Self>) {
        let width = width.clamp(NARROWEST, WIDEST).round();
        if width != self.browser_width {
            self.browser_width = width;
            cx.notify();
        }
    }

    pub fn keep_browser_width(&mut self, width: Option<f32>, cx: &mut Context<Self>) {
        self.browser_width = saved_width(width);
        self.prefs.update(|prefs| prefs.browser_width = width);
        cx.notify();
    }

    /// The pane, when it shows a browser.
    pub fn render_browser(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.fit_browser(cx);
        let pane = self.browsers.pane.as_ref()?;
        let record = self.browsers.records.get(&pane.session)?;
        let page = active_page(record);
        if let Some(page) = page
            && !pane.address.read(cx).focus_handle(cx).is_focused(window)
            && pane.address.read(cx).value() != page.url
        {
            let url = page.url.clone();
            pane.address
                .update(cx, |address, cx| address.set_value(url, window, cx));
        }
        let edge = div()
            .id("browser-resize")
            .absolute()
            .top_0()
            .left_0()
            .h_full()
            .w(px(5.))
            .cursor_col_resize()
            .on_drag(ResizeBrowser, |_, _, _, cx| cx.new(|_| ResizeBrowser))
            .on_click(cx.listener(|shell, event: &ClickEvent, _, cx| {
                if event.click_count() == 2 {
                    shell.keep_browser_width(None, cx);
                }
            }));
        Some(
            div()
                .relative()
                .flex()
                .flex_col()
                .flex_shrink_1()
                .min_w_0()
                .w(px(self.browser_width))
                .h_full()
                .border_l_1()
                .map(crate::phone::covering)
                .border_color(color::edge_soft())
                .bg(color::bg())
                .child(self.browser_tabs(pane, record, cx))
                .child(self.address_bar(pane, page.is_some(), cx))
                .children(
                    page.and_then(|page| page.dialog.as_ref())
                        .map(|dialog| self.dialog_bar(pane, dialog, cx)),
                )
                .child(self.page_view(pane, page, cx))
                .child(edge)
                .into_any_element(),
        )
    }

    fn browser_tabs(&self, pane: &Pane, record: &BrowserRecord, cx: &mut Context<Self>) -> AnyElement {
        let tabs = record.pages.iter().map(|page| {
            let (select, close) = (page.id.clone(), page.id.clone());
            let label = div()
                .id(SharedString::from(format!("tab-{}", page.id)))
                .flex_1()
                .min_w_0()
                .truncate()
                .cursor_pointer()
                .child(tab_label(page))
                .on_click(cx.listener(move |shell, _, _, _| {
                    shell.browser_send(ViewInput::Select { page: select.clone() });
                }));
            let shut = icon_button(
                format!("tab-close-{}", page.id),
                "icons/x.svg",
                "drift.browser.closeTab",
                12.,
            )
            .on_click(cx.listener(move |shell, _, _, _| {
                shell.browser_send(ViewInput::Close { page: close.clone() });
            }));
            div()
                .flex()
                .items_center()
                .gap(px(4.))
                .h(px(28.))
                .w(px(176.))
                .min_w(px(80.))
                .flex_shrink(1.)
                .rounded(corner_px(6.))
                .pl(px(8.))
                .pr(px(2.))
                .text_size(text_px(12.))
                .map(|tab| match page.active {
                    true => tab.bg(color::raised()).text_color(color::ink()),
                    false => tab.text_color(color::ink_muted()).hover(|tab| tab.bg(color::hover())),
                })
                .child(control::hinted(label, page.url.clone()))
                .child(shut)
        });
        let session = pane.session.clone();
        div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap(px(4.))
            .h(reach(40., 52.))
            .pl(px(12.))
            .pr(px(8.))
            .border_b_1()
            .border_color(color::edge_soft())
            .child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap(px(4.))
                    .pr(px(4.))
                    .text_size(text_px(12.))
                    .text_color(color::ink_faint())
                    .child(
                        svg()
                            .path("icons/globe.svg")
                            .size(icon_px(14.))
                            .text_color(color::ink_faint()),
                    )
                    .child(engine_label(record.engine)),
            )
            .child(
                div()
                    .id("browser-tabs")
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap(px(4.))
                    .overflow_x_scroll()
                    .children(tabs),
            )
            .child(
                icon_button("browser-new-tab".into(), "icons/plus.svg", "drift.browser.newTab", 14.)
                    .on_click(cx.listener(|shell, _, _, _| shell.browser_send(ViewInput::NewPage {}))),
            )
            .child(
                icon_button("browser-stop".into(), "icons/power.svg", "drift.browser.stop", 14.)
                    .on_click(cx.listener(move |shell, _, _, cx| shell.stop_browser(session.clone(), cx))),
            )
            .child(
                icon_button("browser-hide".into(), "icons/x.svg", "drift.browser.hide", 14.)
                    .on_click(cx.listener(|shell, _, _, cx| shell.toggle_browser(cx))),
            )
            .into_any_element()
    }

    fn address_bar(&self, pane: &Pane, has_page: bool, cx: &mut Context<Self>) -> AnyElement {
        let go = |id: &'static str, icon: &'static str, hint: &'static str, url: &'static str| {
            icon_button(id.into(), icon, hint, 14.)
                .when(!has_page, |button| button.opacity(0.4))
                .on_click(
                    cx.listener(move |shell, _, _, _| shell.browser_send(ViewInput::Navigate { url: url.into() })),
                )
        };
        div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap(px(4.))
            .h(reach(40., 52.))
            .px(px(8.))
            .border_b_1()
            .border_color(color::edge_soft())
            .child(go(
                "browser-back",
                "icons/chevron-left.svg",
                "drift.browser.back",
                "back",
            ))
            .child(go(
                "browser-forward",
                "icons/chevron-right.svg",
                "drift.browser.forward",
                "forward",
            ))
            .child(go(
                "browser-reload",
                "icons/rotate-ccw.svg",
                "drift.browser.reload",
                "reload",
            ))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .rounded(corner_px(6.))
                    .border_1()
                    .border_color(color::edge())
                    .bg(color::surface())
                    .px(px(10.))
                    .font_family(type_::code_font())
                    .text_size(text_px(12.))
                    .child(Input::new(&pane.address).appearance(false)),
            )
            .into_any_element()
    }

    /// An alert, confirm or prompt on the page; it holds the page until it is answered here or by the agent.
    fn dialog_bar(
        &self,
        pane: &Pane,
        dialog: &drift_types::browser::DialogRecord,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let prompt = dialog.kind == "prompt";
        let answer = pane.answer.clone();
        let reply = move |accept: bool| {
            let answer = answer.clone();
            move |shell: &mut Shell, _: &ClickEvent, _: &mut Window, cx: &mut Context<Shell>| {
                let text = prompt.then(|| answer.read(cx).value().to_string());
                shell.browser_send(ViewInput::Dialog { accept, text });
            }
        };
        let cancel = (dialog.kind != "alert").then(|| {
            div()
                .id("dialog-cancel")
                .rounded(corner_px(6.))
                .px(px(10.))
                .py(px(4.))
                .cursor_pointer()
                .text_color(color::ink_muted())
                .hover(|button| button.bg(color::hover()))
                .child(t("common.cancel"))
                .on_click(cx.listener(reply(false)))
        });
        div()
            .flex()
            .flex_shrink_0()
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            .px(px(12.))
            .py(px(8.))
            .border_b_1()
            .border_color(color::edge_soft())
            .bg(color::raised().opacity(0.6))
            .text_size(text_px(12.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_color(color::ink())
                    .child(dialog.message.clone()),
            )
            .when(prompt, |bar| {
                bar.child(
                    div()
                        .w(px(192.))
                        .rounded(corner_px(6.))
                        .border_1()
                        .border_color(color::edge())
                        .bg(color::surface())
                        .px(px(8.))
                        .child(Input::new(&pane.answer).appearance(false)),
                )
            })
            .children(cancel)
            .child(
                div()
                    .id("dialog-ok")
                    .rounded(corner_px(6.))
                    .px(px(10.))
                    .py(px(4.))
                    .cursor_pointer()
                    .bg(color::accent())
                    .text_color(color::accent_ink())
                    .child(t("drift.browser.ok"))
                    .on_click(cx.listener(reply(true))),
            )
            .into_any_element()
    }

    fn page_view(&self, pane: &Pane, page: Option<&PageRecord>, cx: &mut Context<Self>) -> AnyElement {
        let area = pane.area.clone();
        let measure = canvas(move |bounds, _, _| area.set(Some(bounds)), |_, _, _, _| {})
            .absolute()
            .size_full();
        let picture = pane.shown.as_ref().zip(pane.area.get()).map(|(shown, area)| {
            let at = picture_bounds(area, shown.width, shown.height);
            img(shown.image.clone())
                .absolute()
                .left(at.origin.x - area.origin.x)
                .top(at.origin.y - area.origin.y)
                .w(at.size.width)
                .h(at.size.height)
        });
        let waiting = pane.shown.is_none().then(|| {
            div()
                .absolute()
                .left_0()
                .right_0()
                .top_1_3()
                .text_center()
                .text_size(text_px(14.))
                .text_color(color::ink_faint())
                .child(t("drift.browser.waiting"))
        });
        let switching = pane
            .shown
            .as_ref()
            .zip(page)
            .is_some_and(|(shown, page)| shown.page != page.id)
            .then(|| {
                let line = div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .h(px(2.))
                    .overflow_hidden()
                    .bg(color::accent().opacity(0.2))
                    .child(motion::sliding(div().bg(color::accent()), "browser-loading", 0.4));
                let over = div().absolute().inset_0().bg(color::bg().opacity(0.4)).child(line);
                motion::after(over, "browser-switching", BLINK)
            });
        let pressed = |button: MouseButton| {
            cx.listener(
                move |shell: &mut Shell, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Shell>| {
                    shell.focus_page(window, cx);
                    if let Some(pane) = &shell.browsers.pane {
                        let details = MouseDetails {
                            button: Some(button),
                            clicks: Some(event.click_count as u32),
                            modifiers: modifier_bits(&event.modifiers),
                            ..MouseDetails::default()
                        };
                        pane.mouse("down", event.position, details);
                    }
                    cx.stop_propagation();
                },
            )
        };
        let released = |button: MouseButton| {
            cx.listener(
                move |shell: &mut Shell, event: &MouseUpEvent, _: &mut Window, _: &mut Context<Shell>| {
                    if let Some(pane) = &shell.browsers.pane {
                        let details = MouseDetails {
                            button: Some(button),
                            clicks: Some(event.click_count as u32),
                            modifiers: modifier_bits(&event.modifiers),
                            ..MouseDetails::default()
                        };
                        pane.mouse("up", event.position, details);
                    }
                },
            )
        };
        div()
            .id("browser-page")
            .relative()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .bg(color::raised().opacity(0.4))
            .cursor(pane.cursor)
            .track_focus(&pane.focus)
            .child(measure)
            .children(picture)
            .children(waiting)
            .children(switching)
            .child(crate::wheel::taken())
            .on_mouse_down(MouseButton::Left, pressed(MouseButton::Left))
            .on_mouse_down(MouseButton::Right, pressed(MouseButton::Right))
            .on_mouse_down(MouseButton::Middle, pressed(MouseButton::Middle))
            .on_mouse_up(MouseButton::Left, released(MouseButton::Left))
            .on_mouse_up(MouseButton::Right, released(MouseButton::Right))
            .on_mouse_up(MouseButton::Middle, released(MouseButton::Middle))
            .on_mouse_move(cx.listener(|shell, event: &MouseMoveEvent, _, _| {
                if let Some(pane) = &shell.browsers.pane {
                    let held = match event.pressed_button {
                        Some(MouseButton::Left) => 1,
                        Some(MouseButton::Right) => 2,
                        Some(MouseButton::Middle) => 4,
                        _ => 0,
                    };
                    let details = MouseDetails {
                        modifiers: modifier_bits(&event.modifiers),
                        held,
                        ..MouseDetails::default()
                    };
                    pane.mouse("move", event.position, details);
                }
            }))
            .on_scroll(cx.listener(|shell, event: &ScrollEvent, _, cx| {
                if let Some(pane) = &shell.browsers.pane {
                    let delta = match event.delta {
                        ScrollDelta::Pixels(delta) => (f32::from(delta.x), f32::from(delta.y)),
                        ScrollDelta::Lines(lines) | ScrollDelta::Pages(lines) => (lines.x * 40., lines.y * 40.),
                    };
                    let details = MouseDetails {
                        // The page scrolls down for a positive delta, the window's wheel up.
                        delta: Some((f64::from(-delta.0), f64::from(-delta.1))),
                        modifiers: modifier_bits(&event.modifiers),
                        ..MouseDetails::default()
                    };
                    pane.mouse("wheel", event.position, details);
                }
                cx.stop_propagation();
            }))
            .on_drop(cx.listener(|shell, paths: &ExternalPaths, window, cx| {
                shell.dropping = false;
                shell.drop_on_page(paths.paths().to_vec(), window, cx);
            }))
            .on_key_down(cx.listener(|shell, event: &KeyDownEvent, _, cx| {
                shell.page_key(event, cx);
                cx.stop_propagation();
            }))
            .on_key_up(cx.listener(|shell, event: &KeyUpEvent, _, cx| {
                shell.page_key_up(event);
                cx.stop_propagation();
            }))
            .into_any_element()
    }

    /// Files dropped on the page go to it, where the pointer is, up to what one message holds.
    fn drop_on_page(&mut self, paths: Vec<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        let at = self
            .browsers
            .pane
            .as_ref()
            .and_then(|pane| pane.page_point(window.mouse_position()));
        let Some((x, y)) = at else {
            return;
        };
        self.focus_page(window, cx);
        let reading = crate::host::files::read(paths, cx);
        cx.spawn(async move |this, cx| {
            let (mut files, mut skipped, mut total) = (Vec::new(), Vec::new(), 0);
            for file in reading.await {
                let Ok(bytes) = file.bytes else {
                    skipped.push(file.name);
                    continue;
                };
                total += bytes.len();
                if total > PANE_FILES {
                    skipped.push(file.name);
                    continue;
                }
                files.push(PaneFile {
                    mime: crate::attach::mime(&file.name, &bytes).into(),
                    data: BASE64.encode(&bytes),
                    name: file.name,
                });
            }
            this.update(cx, |this, cx| {
                let text = String::new();
                this.browser_send(ViewInput::Drop { x, y, text, files });
                if !skipped.is_empty() {
                    let files = skipped.join(", ");
                    this.fail_with(t_with("drift.browser.filesTooLarge", &[("files", &files)]), cx);
                }
            })
            .ok();
        })
        .detach();
    }

    /// A key pressed on the page: typed as text when it types, else sent as the key; Ctrl+V pastes what the user
    /// copied, since the browser's clipboard is its own.
    fn page_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let keystroke = &event.keystroke;
        let held = &keystroke.modifiers;
        if (held.control || held.platform) && keystroke.key == "v" {
            let copied = cx.read_from_clipboard();
            let text = copied.as_ref().and_then(ClipboardItem::text).unwrap_or_default();
            let image = copied
                .iter()
                .flat_map(ClipboardItem::entries)
                .find_map(|entry| match entry {
                    ClipboardEntry::Image(image) => Some(PaneFile {
                        name: format!("image.{}", image.format.extension()),
                        mime: image.format.mime_type().into(),
                        data: BASE64.encode(&image.bytes),
                    }),
                    _ => None,
                });
            return self.browser_send(ViewInput::Paste {
                text,
                files: image.into_iter().collect(),
            });
        }
        if let Some(text) = typed(keystroke) {
            return self.browser_send(ViewInput::Text { text });
        }
        self.send_key("down", keystroke);
    }

    fn page_key_up(&mut self, event: &KeyUpEvent) {
        if typed(&event.keystroke).is_none() {
            self.send_key("up", &event.keystroke);
        }
    }

    fn send_key(&self, event: &str, keystroke: &gpui_kit::Keystroke) {
        let Some(key) = dom_key(keystroke) else {
            return;
        };
        self.browser_send(ViewInput::Key(KeyInput {
            event: event.into(),
            key: key.key,
            code: key.code,
            key_code: key.key_code,
            modifiers: modifier_bits(&keystroke.modifiers),
        }));
    }
}

fn decode(frame: Arc<Frame>, renderer: gpui_kit::SvgRenderer) -> Option<Shown> {
    let image = Image::from_bytes(ImageFormat::Jpeg, frame.jpeg.clone())
        .to_image_data(renderer)
        .ok()?;
    Some(Shown {
        image,
        page: frame.page.clone(),
        width: frame.width as f32,
        height: frame.height as f32,
    })
}

pub fn engine_label(kind: Kind) -> &'static str {
    match kind {
        Kind::Chrome => "Chrome",
        Kind::Edge => "Edge",
        Kind::Firefox => "Firefox",
        Kind::Camoufox => "Camoufox",
        Kind::Ie => t("drift.settings.browser.engine.ie"),
    }
}

fn icon_button(id: String, icon: &'static str, hint: &'static str, size: f32) -> gpui_kit::Stateful<gpui_kit::Div> {
    let button = div()
        .id(SharedString::from(id))
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .size(reach(28., 40.))
        .rounded(corner_px(6.))
        .cursor_pointer()
        .hover(|button| button.bg(color::hover()))
        .child(svg().path(icon).size(icon_px(size)).text_color(color::ink_faint()));
    control::hinted(button, t(hint))
}

#[cfg(test)]
mod tests {
    use gpui_kit::{Bounds, point, px, size};

    use super::picture_bounds;

    #[test]
    fn a_wide_page_fits_the_area_width_and_centres_down_it() {
        let area = Bounds {
            origin: point(px(100.), px(50.)),
            size: size(px(400.), px(400.)),
        };
        let at = picture_bounds(area, 800., 400.);
        assert_eq!((at.size.width, at.size.height), (px(400.), px(200.)));
        assert_eq!((at.origin.x, at.origin.y), (px(100.), px(150.)));
    }
}
