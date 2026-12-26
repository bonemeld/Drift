//! The debug dock the context meter opens: the meter's card kept open, then every message of the conversation as
//! the engine holds it, each unfolding to its JSON.

use std::collections::HashSet;

use drift_types::session::{MessageWithParts, Role};
use gpui_kit::component::text::TextView;
use gpui_kit::{
    AnyElement, AppContext as _, ClickEvent, Context, FontWeight, InteractiveElement as _, IntoElement, ListAlignment,
    ListState, ParentElement as _, Render, SharedString, StatefulInteractiveElement as _, Styled as _, WeakEntity,
    Window, div, list, prelude::FluentBuilder as _, svg,
};

use crate::app::Shell;
use crate::design::{color, control, corner_px, icon_px, px, reach, text_px, type_};
use crate::i18n::t;

pub const WIDTH: f32 = 420.;
const NARROWEST: f32 = 300.;
const WIDEST: f32 = 1200.;
/// JSON longer than this shows as plain text, as colouring it would stall the window.
const COLOURED: usize = 200_000;

pub struct Debug {
    session: String,
    list: ListState,
    expanded: HashSet<String>,
}

/// The dock's edge, being dragged.
pub struct ResizeDebug;

impl Render for ResizeDebug {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        gpui_kit::Empty
    }
}

pub fn saved_width(saved: Option<f32>) -> f32 {
    saved.map_or(WIDTH, |width| width.clamp(NARROWEST, WIDEST))
}

impl Shell {
    /// The meter's click: shows the dock for the open conversation, or hides it.
    pub fn toggle_debug(&mut self, cx: &mut Context<Self>) {
        self.debug = match self.debug.take() {
            Some(_) => None,
            None => self.open_session(cx).map(|session| Debug {
                session,
                list: ListState::new(0, ListAlignment::Top, px(400.)),
                expanded: HashSet::new(),
            }),
        };
        let session = self.debug.as_ref().map(|debug| debug.session.clone());
        if let Some(model) = session.and_then(|session| self.choice(Some(&session)).model) {
            self.refresh_usage(&model.provider, false, cx);
        }
        cx.notify();
    }

    pub fn resize_debug(&mut self, width: f32, cx: &mut Context<Self>) {
        let width = width.clamp(NARROWEST, WIDEST).round();
        if width != self.debug_width {
            self.debug_width = width;
            cx.notify();
        }
    }

    pub fn keep_debug_width(&mut self, width: Option<f32>, cx: &mut Context<Self>) {
        self.debug_width = saved_width(width);
        self.prefs.update(|prefs| prefs.debug_width = width);
        cx.notify();
    }

    fn toggle_debug_row(&mut self, index: usize, id: &str, cx: &mut Context<Self>) {
        let Some(debug) = self.debug.as_mut() else {
            return;
        };
        if !debug.expanded.remove(id) {
            debug.expanded.insert(id.to_string());
        }
        debug.list.remeasure_items(index..index + 1);
        cx.notify();
    }

    /// The dock, when open; it follows the open conversation and closes with none.
    pub fn render_debug(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let open = self.open_session(cx);
        let debug = self.debug.as_mut()?;
        let Some(session) = open else {
            self.debug = None;
            return None;
        };
        let count = self.transcript.read(cx).messages().len() + 1;
        if debug.session != session {
            debug.session = session;
            debug.expanded.clear();
            debug.list.reset(count);
        } else if debug.list.item_count() != count {
            debug.list.reset(count);
        }
        let rows = list(
            debug.list.clone(),
            cx.processor(|shell, index, _, cx| shell.debug_item(index, cx)),
        )
        .flex_1()
        .min_h_0();
        let header = div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .h(reach(40., 52.))
            .pl(px(16.))
            .pr(px(8.))
            .border_b_1()
            .border_color(color::edge_soft())
            .child(div().flex_1().text_size(text_px(13.)).child(t("drift.debug.context")))
            .child(
                control::hinted(
                    div()
                        .id("debug-close")
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(reach(28., 44.))
                        .rounded(corner_px(6.))
                        .cursor_pointer()
                        .hover(|button| button.bg(color::hover()))
                        .child(
                            svg()
                                .path("icons/x.svg")
                                .size(icon_px(14.))
                                .text_color(color::ink_faint()),
                        ),
                    t("common.close"),
                )
                .on_click(cx.listener(|shell, _, _, cx| shell.toggle_debug(cx))),
            );
        let edge = div()
            .id("debug-resize")
            .absolute()
            .top_0()
            .left_0()
            .h_full()
            .w(px(5.))
            .cursor_col_resize()
            .on_drag(ResizeDebug, |_, _, _, cx| cx.new(|_| ResizeDebug))
            .on_click(cx.listener(|shell, event: &ClickEvent, _, cx| {
                if event.click_count() == 2 {
                    shell.keep_debug_width(None, cx);
                }
            }));
        Some(
            div()
                .relative()
                .flex()
                .flex_col()
                .flex_shrink_1()
                .min_w_0()
                .w(px(self.debug_width))
                .h_full()
                .border_l_1()
                .map(crate::phone::covering)
                .border_color(color::edge_soft())
                .bg(color::bg())
                .child(header)
                .child(rows)
                .child(edge)
                .into_any_element(),
        )
    }

    /// The meter's card first, then one row per message.
    fn debug_item(&mut self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let Some(debug) = &self.debug else {
            return div().into_any_element();
        };
        if index == 0 {
            return div()
                .px(px(16.))
                .py(px(12.))
                .border_b_1()
                .border_color(color::edge_soft())
                .child(crate::meter::details(self, &debug.session, cx))
                .into_any_element();
        }
        let shell = cx.weak_entity();
        let transcript = self.transcript.read(cx);
        let Some(message) = transcript.messages().get(index - 1) else {
            return div().into_any_element();
        };
        let open = debug.expanded.contains(&message.info.id);
        debug_row(index, message, open, shell)
    }
}

fn debug_row(index: usize, message: &MessageWithParts, open: bool, shell: WeakEntity<Shell>) -> AnyElement {
    let id = message.info.id.clone();
    let role = serde_json::to_value(message.info.role)
        .ok()
        .and_then(|role| role.as_str().map(str::to_string))
        .unwrap_or_default();
    let line = div()
        .id(SharedString::from(format!("debug-{id}")))
        .flex()
        .items_center()
        .gap(px(8.))
        .px(px(16.))
        .py(px(6.))
        .cursor_pointer()
        .text_size(text_px(12.))
        .hover(|line| line.bg(color::hover()))
        .child(
            div()
                .flex_shrink_0()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(match message.info.role {
                    Role::User => color::accent(),
                    _ => color::ink(),
                })
                .child(role),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .font_family(type_::code_font())
                .text_color(color::ink_faint())
                .child(id.clone()),
        )
        .child(
            div()
                .flex_shrink_0()
                .text_color(color::ink_faint())
                .child(crate::clock::time_of_day(message.info.created_at)),
        )
        .on_click(move |_, _, cx| {
            shell
                .update(cx, |shell, cx| shell.toggle_debug_row(index, &id, cx))
                .ok();
        });
    div()
        .border_b_1()
        .border_color(color::edge_soft())
        .child(line)
        .when(open, |row| row.child(json_view(message)))
        .into_any_element()
}

fn json_view(message: &MessageWithParts) -> AnyElement {
    let text = serde_json::to_string_pretty(message).unwrap_or_default();
    let shown = match text.len() > COLOURED {
        true => div()
            .font_family(type_::code_font())
            .text_size(text_px(11.))
            .text_color(color::ink_muted())
            .child(text)
            .into_any_element(),
        false => TextView::markdown(
            SharedString::from(format!("debug-json-{}", message.info.id)),
            format!("```json\n{text}\n```"),
        )
        .selectable(true)
        .into_any_element(),
    };
    div()
        .id(SharedString::from(format!("debug-body-{}", message.info.id)))
        .max_h(px(384.))
        .overflow_y_scroll()
        .border_t_1()
        .border_color(color::edge_soft())
        .px(px(12.))
        .py(px(8.))
        .text_size(text_px(11.))
        .child(shown)
        .into_any_element()
}
