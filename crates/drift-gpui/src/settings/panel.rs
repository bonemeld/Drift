//! A row that opens a panel of entries under it, and the pieces a panel is built from.

use gpui_kit::{
    AnyElement, Context, Div, InteractiveElement as _, IntoElement as _, ParentElement as _, SharedString, Stateful,
    StatefulInteractiveElement as _, Styled as _, div, prelude::FluentBuilder as _, svg,
};

use super::rows;
use crate::app::Shell;
use crate::design::{color, control, corner_px, icon_px, px, text_px};

/// A disclosure's row: what it says, and whether it is open.
pub struct Head {
    pub id: SharedString,
    pub title: SharedString,
    pub description: SharedString,
    /// Shown before the chevron.
    pub actions: Vec<AnyElement>,
    /// None when there is nothing to open.
    pub open: Option<bool>,
}

impl Shell {
    fn fold_panel(&mut self, id: &SharedString, cx: &mut Context<Self>) {
        if let Some(settings) = self.settings()
            && !settings.unfolded.remove(id)
        {
            settings.unfolded.insert(id.clone());
        }
        cx.notify();
    }
}

/// `head` with `body` under it, which is given only while open.
pub fn disclosure(head: Head, body: Option<AnyElement>, cx: &mut Context<Shell>) -> AnyElement {
    let id = head.id.clone();
    let chevron = match head.open.unwrap_or_default() {
        true => "icons/chevron-down.svg",
        false => "icons/chevron-right.svg",
    };
    let opens = head.open.is_some();
    let row = rows::row(head.id, head.title, head.description)
        .border_b_0()
        .children(head.actions)
        .when(opens, |row| {
            row.cursor_pointer()
                .hover(|row| row.bg(color::raised().opacity(0.4)))
                .on_click(cx.listener(move |shell, _, _, cx| shell.fold_panel(&id, cx)))
                .child(
                    div()
                        .p(px(7.))
                        .child(svg().path(chevron).size(icon_px(14.)).text_color(color::ink_faint())),
                )
        });
    div()
        .border_b_1()
        .border_color(color::edge().opacity(0.7))
        .child(row)
        .children(body.map(|body| {
            div()
                .mx(px(4.))
                .mb(px(12.))
                .overflow_hidden()
                .rounded(corner_px(8.))
                .border_1()
                .border_color(color::edge())
                .bg(color::surface().opacity(0.55))
                .child(body)
        }))
        .into_any_element()
}

/// One entry of a panel; its `remover`s show while it is hovered.
pub fn line() -> Div {
    div()
        .group("panel-line")
        .flex()
        .items_center()
        .gap(px(12.))
        .min_h(px(40.))
        .border_b_1()
        .border_color(color::edge().opacity(0.6))
        .px(px(12.))
        .py(px(6.))
        .text_size(text_px(12.))
        .text_color(color::ink_muted())
}

/// The form or note that ends a panel.
pub fn foot(child: AnyElement) -> AnyElement {
    div().p(px(8.)).child(child).into_any_element()
}

/// Small print under a panel's form.
pub fn note(text: impl Into<SharedString>) -> AnyElement {
    div()
        .px(px(12.))
        .pb(px(10.))
        .text_size(text_px(12.))
        .text_color(color::ink_faint())
        .child(text.into())
        .into_any_element()
}

/// A bare icon that says what it does when pointed at.
pub fn icon_button(id: impl Into<SharedString>, icon: &'static str, says: impl Into<SharedString>) -> Stateful<Div> {
    let button = div()
        .id(id.into())
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .size(px(28.))
        .rounded(corner_px(6.))
        .cursor_pointer()
        .hover(|button| button.bg(color::raised()))
        .child(svg().path(icon).size(icon_px(14.)).text_color(color::ink_faint()));
    control::hinted(button, says)
}

/// An icon button of a panel's line, shown while the line is hovered.
pub fn line_button(id: impl Into<SharedString>, icon: &'static str, says: impl Into<SharedString>) -> Stateful<Div> {
    icon_button(id, icon, says)
        .opacity(0.)
        .group_hover("panel-line", |button| button.opacity(1.))
}
