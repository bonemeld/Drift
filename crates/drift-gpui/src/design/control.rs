//! Controls: the few buttons every card and dialog is built from.

use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::{
    Div, ElementId, FontWeight, InteractiveElement as _, ParentElement as _, SharedString, Stateful,
    StatefulInteractiveElement as _, Styled as _, div, px,
};

use super::color;

#[derive(Clone, Copy, PartialEq)]
pub enum Tone {
    /// One choice among several.
    Plain,
    /// Refuses, removes or stops something.
    Danger,
    /// The one a card is there for.
    Primary,
}

/// A small bordered button; the caller adds what a click does.
pub fn button(id: impl Into<ElementId>, label: impl Into<SharedString>, tone: Tone) -> Stateful<Div> {
    let button = div()
        .id(id)
        .flex()
        .flex_shrink_0()
        .items_center()
        .rounded(px(6.))
        .border_1()
        .text_size(px(12.))
        .cursor_pointer()
        .child(label.into());
    match tone {
        Tone::Plain => button
            .px(px(10.))
            .py(px(4.))
            .border_color(color::edge())
            .text_color(color::ink_muted())
            .hover(|button| button.border_color(color::edge_strong()).text_color(color::ink())),
        Tone::Danger => button
            .px(px(10.))
            .py(px(4.))
            .border_color(color::danger().opacity(0.4))
            .text_color(color::danger())
            .hover(|button| button.bg(color::danger().opacity(0.1))),
        Tone::Primary => button
            .px(px(12.))
            .py(px(6.))
            .border_color(color::accent().opacity(0.6))
            .bg(color::accent().opacity(0.15))
            .font_weight(FontWeight::MEDIUM)
            .text_color(color::ink())
            .hover(|button| button.bg(color::accent().opacity(0.25))),
    }
}

/// `element` saying `text` when the pointer rests on it.
pub fn hinted(element: Stateful<Div>, text: impl Into<SharedString>) -> Stateful<Div> {
    let text = text.into();
    element.tooltip(move |window, cx| Tooltip::new(text.clone()).build(window, cx))
}
