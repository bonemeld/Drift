//! Devices asking to connect to this computer: a dialog over everything names each and shows its code, which its
//! own screen shows too, and its user accepts or declines it. Closing the dialog leaves the device waiting.

use std::collections::HashSet;
use std::time::Duration;

use drift_remote::{Prompt, Signal};
use gpui_kit::{
    AnyElement, Context, FocusHandle, FontWeight, InteractiveElement as _, IntoElement as _, KeyDownEvent,
    ParentElement as _, StatefulInteractiveElement as _, Styled as _, Window, black, div, prelude::FluentBuilder as _,
};
use tokio::sync::mpsc::UnboundedReceiver;

use crate::app::Shell;
use crate::design::control::{self, Tone};
use crate::design::{color, corner_px, motion, px, text_px, type_};
use crate::i18n::{t, t_with};

pub struct Linking {
    /// Oldest first; the first not closed is shown.
    asking: Vec<Prompt>,
    closed: HashSet<String>,
    problem: Option<String>,
    focus: FocusHandle,
}

impl Linking {
    pub fn new(cx: &mut Context<Shell>) -> Self {
        Self {
            asking: Vec::new(),
            closed: HashSet::new(),
            problem: None,
            focus: cx.focus_handle(),
        }
    }

    fn shown(&self) -> Option<&Prompt> {
        self.asking.iter().find(|asking| !self.closed.contains(&asking.id))
    }
}

impl Shell {
    /// Lets devices in from now on when Remote Access was left on, and follows what the gateway says.
    pub fn follow_remote(
        &self,
        mut signals: UnboundedReceiver<Signal>,
        listen: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let resumed = listen.then(|| {
            self.host.remote.run(|access| async move {
                access.resume().await;
                Ok(())
            })
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Some(resumed) = resumed
                && let Err(error) = resumed.await
            {
                eprintln!("drift-gpui: remote access: {error}");
            }
            while let Some(signal) = signals.recv().await {
                let heard = this.update_in(cx, |shell, window, cx| match signal {
                    Signal::Changed => shell.read_remote(cx),
                    Signal::Requests { asking } => {
                        if asking {
                            // The one to answer is asked here, whichever computer the window shows.
                            shell.show_computer(None, false, cx);
                            window.activate_window();
                        }
                        shell.read_requests(window, cx);
                    }
                });
                if heard.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    fn read_requests(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let read = self.host.remote.run(|access| async move { Ok(access.requests()) });
        cx.spawn_in(window, async move |this, cx| {
            let asking = read.await.unwrap_or_default();
            let next = asking.iter().map(|asking| asking.expires_at).min();
            this.update_in(cx, |shell, window, cx| shell.take_requests(asking, window, cx))
                .ok();
            // Nothing says when a request runs out, so it is looked at again then.
            if let Some(expires) = next {
                let left = (expires - crate::clock::now_ms()).max(0) as u64;
                cx.background_executor().timer(Duration::from_millis(left + 100)).await;
                this.update_in(cx, |shell, window, cx| shell.read_requests(window, cx))
                    .ok();
            }
        })
        .detach();
    }

    pub fn take_requests(&mut self, asking: Vec<Prompt>, window: &mut Window, cx: &mut Context<Self>) {
        let before = self.host.linking.shown().map(|shown| shown.id.clone());
        self.host.linking.asking = asking;
        self.show_request(before, window, cx);
    }

    /// Gives the keyboard to a request now shown, or back once none is.
    fn show_request(&mut self, before: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let now = self.host.linking.shown().map(|shown| shown.id.clone());
        if now != before {
            self.host.linking.problem = None;
            match (now, self.modal.open.is_some()) {
                (Some(_), _) => self.host.linking.focus.focus(window, cx),
                (None, true) => self.modal.focus_dialog(window, cx),
                (None, false) => self.modal.closed = true,
            }
        }
        cx.notify();
    }

    fn answer_request(&mut self, id: String, accept: bool, window: &mut Window, cx: &mut Context<Self>) {
        let answered = self
            .host
            .remote
            .run(move |access| async move { Ok(access.answer(&id, accept)) });
        cx.spawn_in(window, async move |this, cx| {
            if let Err(error) = answered.await {
                this.update(cx, |shell, cx| {
                    shell.host.linking.problem = Some(error.to_string());
                    cx.notify();
                })
                .ok();
            }
        })
        .detach();
    }

    fn close_request(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.host.linking.shown().map(|shown| shown.id.clone()) else {
            return;
        };
        self.host.linking.closed.insert(id.clone());
        self.show_request(Some(id), window, cx);
    }

    pub fn render_request(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let asking = self.host.linking.shown()?;
        let name = [("name", asking.name.as_str())];
        let answer = |accept: bool, cx: &mut Context<Self>| {
            let id = asking.id.clone();
            let (key, label, tone) = match accept {
                true => ("request-accept", "drift.remote.request.accept", Tone::Solid),
                false => ("request-decline", "drift.remote.request.decline", Tone::Plain),
            };
            control::button(key, t(label), tone)
                .justify_center()
                .min_w(px(96.))
                .h(px(36.))
                .when(!accept, |button| button.border_color(color::edge_strong()))
                .on_click(cx.listener(move |shell, _, window, cx| {
                    shell.answer_request(id.clone(), accept, window, cx);
                }))
        };
        let line = |text: String, ink| div().text_size(text_px(12.)).text_color(ink).child(text);
        let card = div()
            .id("request-card")
            .role(gpui_kit::Role::Dialog)
            .aria_label(t_with("drift.remote.request.title", &name))
            .occlude()
            .flex()
            .flex_col()
            .items_center()
            .text_center()
            .w(px(384.))
            .p(px(20.))
            .rounded(corner_px(12.))
            .border_1()
            .border_color(color::edge_strong())
            .bg(color::overlay())
            .shadow_lg()
            .child(
                div()
                    .text_size(text_px(14.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(t_with("drift.remote.request.title", &name)),
            )
            .child(
                line(
                    t_with("drift.remote.request.from", &[("address", &asking.address)]),
                    color::ink_faint(),
                )
                .mt(px(4.)),
            )
            .child(
                div()
                    .id("request-code")
                    .role(gpui_kit::Role::Label)
                    .aria_label(asking.code.clone())
                    .my(px(16.))
                    .font_family(type_::code_font())
                    .text_size(text_px(32.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(asking.code.clone()),
            )
            .child(line(t_with("drift.remote.request.compare", &name), color::ink_muted()))
            .children(
                self.host
                    .linking
                    .problem
                    .clone()
                    .map(|problem| line(problem, color::danger()).mt(px(12.))),
            )
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .mt(px(20.))
                    .child(answer(false, cx))
                    .child(answer(true, cx)),
            );
        let overlay = div()
            .id("request")
            .track_focus(&self.host.linking.focus)
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(black().opacity(0.5))
            .occlude()
            .on_key_down(cx.listener(|shell, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    cx.stop_propagation();
                    shell.close_request(window, cx);
                }
            }))
            .child(card);
        Some(motion::fade_in(overlay, "request-fade", motion::ENTER).into_any_element())
    }
}
