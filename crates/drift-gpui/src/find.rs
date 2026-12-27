//! The find bar in the header: what is typed settles for a moment, then the open conversation is searched for it.

use std::time::Duration;

use gpui_kit::component::input::{Escape, Input, InputEvent, InputState, SelectAll};
use gpui_kit::{
    AnyElement, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, Subscription, Task, Window, div, prelude::FluentBuilder as _, svg,
};

use crate::app::Shell;
use crate::design::{color, control, corner_px, icon_px, px, reach, slim, text_px};
use crate::i18n::{reword, t};

/// Keystrokes settle before the conversation is searched.
const SETTLE: Duration = Duration::from_millis(150);

pub struct FindBar {
    input: Entity<InputState>,
    /// The search still waiting out its pause.
    settling: Option<Task<()>>,
}

impl FindBar {
    pub fn reword(&self, window: &mut Window, cx: &mut Context<Shell>) {
        reword(&self.input, "drift.search.transcript.placeholder", window, cx);
    }

    pub fn new(window: &mut Window, cx: &mut Context<Shell>) -> (Self, Subscription) {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(t("drift.search.transcript.placeholder")));
        let typing = cx.subscribe_in(&input, window, |shell, _, event: &InputEvent, _, cx| match event {
            InputEvent::Change => shell.settle_find(cx),
            InputEvent::PressEnter { shift, .. } => match shell.find_bar.settling.is_some() {
                true => shell.find_now(cx),
                false => shell.step_find(!shift, cx),
            },
            _ => {}
        });
        (Self { input, settling: None }, typing)
    }
}

impl Shell {
    pub fn open_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.open_session(cx).is_none() {
            return;
        }
        let already = self.transcript.read(cx).finding();
        self.find_bar.input.update(cx, |input, cx| input.focus(window, cx));
        if already {
            return window.dispatch_action(Box::new(SelectAll), cx);
        }
        self.show_find("", None, window, cx);
    }

    /// Opens the bar on `query` in the conversation just opened, starting at the message a sidebar search found.
    pub fn find_from(&mut self, query: &str, message: String, window: &mut Window, cx: &mut Context<Self>) {
        self.show_find(query, Some(message), window, cx);
    }

    fn show_find(&mut self, query: &str, start_at: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.find_bar
            .input
            .update(cx, |input, cx| input.set_value(query.to_string(), window, cx));
        self.find_bar.settling = None;
        self.transcript
            .update(cx, |transcript, cx| transcript.find(query, start_at, cx));
        cx.notify();
    }

    #[cfg(feature = "snapshot")]
    pub fn stage_find(&mut self, words: &str, back: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.show_find(words, None, window, cx);
        for _ in 0..back {
            self.step_find(false, cx);
        }
    }

    pub fn close_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.find_bar.settling = None;
        self.transcript.update(cx, |transcript, cx| transcript.close_find(cx));
        self.rest(window, cx);
        cx.notify();
    }

    fn settle_find(&mut self, cx: &mut Context<Self>) {
        if self.find_bar.input.read(cx).value().trim().is_empty() {
            return self.find_now(cx);
        }
        self.find_bar.settling = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SETTLE).await;
            this.update(cx, |this, cx| this.find_now(cx)).ok();
        }));
    }

    fn find_now(&mut self, cx: &mut Context<Self>) {
        self.find_bar.settling = None;
        let query = self.find_bar.input.read(cx).value().to_string();
        self.transcript.update(cx, |transcript, cx| {
            if transcript.finding() {
                transcript.find(&query, None, cx);
            }
        });
        cx.notify();
    }

    fn step_find(&mut self, forward: bool, cx: &mut Context<Self>) {
        self.transcript
            .update(cx, |transcript, cx| transcript.step_find(forward, cx));
        cx.notify();
    }

    /// The header's find button, or the bar it opens to.
    pub fn render_find(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let transcript = self.transcript.read(cx);
        transcript.session_id()?;
        if !transcript.finding() {
            let button = control::hinted(
                crate::app::header_icon("header-search", "icons/search.svg", false),
                self.hint("drift.search.transcript", "findInSession"),
            )
            .on_click(cx.listener(|shell, _, window, cx| shell.open_find(window, cx)));
            return Some(button.into_any_element());
        }
        let found = transcript.found();
        let any = found.is_some_and(|(_, total)| total > 0);
        let bar = div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap(px(4.))
            .h(reach(28., 40.))
            .ml(px(8.))
            .when(slim(), |bar| bar.flex_1().min_w_0().ml_0())
            .px(px(6.))
            .rounded(corner_px(6.))
            .border_1()
            .border_color(color::edge())
            .bg(color::overlay())
            .capture_action(cx.listener(|shell, _: &Escape, window, cx| {
                cx.stop_propagation();
                shell.close_find(window, cx);
            }))
            .child(
                svg()
                    .path("icons/search.svg")
                    .size(icon_px(14.))
                    .flex_shrink_0()
                    .text_color(color::ink_faint()),
            )
            .child(
                div()
                    .map(|field| match slim() {
                        true => field.flex_1().min_w_0().text_size(text_px(14.)),
                        false => field.w(px(176.)).text_size(text_px(12.)),
                    })
                    .child(Input::new(&self.find_bar.input).appearance(false)),
            )
            .children(found.map(|(at, total)| {
                div()
                    .flex_shrink_0()
                    .text_size(text_px(11.))
                    .text_color(color::ink_faint())
                    .child(format!("{at}/{total}"))
            }))
            .child(
                step("find-previous", "icons/arrow-up.svg", "drift.search.previous", any)
                    .on_click(cx.listener(|shell, _, _, cx| shell.step_find(false, cx))),
            )
            .child(
                step("find-next", "icons/arrow-down.svg", "drift.search.next", any)
                    .on_click(cx.listener(|shell, _, _, cx| shell.step_find(true, cx))),
            )
            // A phone's header has its back arrow for this.
            .when(!slim(), |bar| {
                bar.child(
                    step("find-close", "icons/x.svg", "drift.search.close", true)
                        .on_click(cx.listener(|shell, _, window, cx| shell.close_find(window, cx))),
                )
            });
        Some(bar.into_any_element())
    }
}

fn step(id: &'static str, icon: &'static str, hint: &'static str, usable: bool) -> gpui_kit::Stateful<gpui_kit::Div> {
    let button = div()
        .id(id)
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .size(reach(20., 40.))
        .rounded(corner_px(4.))
        .when(!usable, |button| button.opacity(0.4))
        .when(usable, |button| {
            button.cursor_pointer().hover(|button| button.bg(color::hover()))
        })
        .child(svg().path(icon).size(icon_px(12.)).text_color(color::ink_faint()));
    control::hinted(button, t(hint))
}
