//! Controls: the few buttons every card and dialog is built from.

use std::rc::Rc;

use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::{
    App, Div, ElementId, FontWeight, HitboxBehavior, InteractiveElement as _, LongPressEvent, MouseButton,
    MouseDownEvent, ParentElement as _, Pixels, PlatformInput, Point, SharedString, Stateful,
    StatefulInteractiveElement as _, Styled as _, TouchPhase, Window, canvas, div, svg, transparent_black,
};

use super::{color, corner_px, icon_px, motion, px, reach, text_px, touch};

#[derive(Clone, Copy, PartialEq)]
pub enum Tone {
    /// One choice among several.
    Plain,
    /// Refuses, removes or stops something.
    Danger,
    /// The one a card is there for.
    Primary,
    /// What a form is for: filled with the accent.
    Solid,
}

/// A small bordered button; the caller adds what a click does.
pub fn button(id: impl Into<ElementId>, label: impl Into<SharedString>, tone: Tone) -> Stateful<Div> {
    let label = label.into();
    let button = div()
        .id(id)
        .role(gpui_kit::Role::Button)
        .aria_label(label.clone())
        .flex()
        .flex_shrink_0()
        .items_center()
        .rounded(corner_px(6.))
        .border_1()
        .text_size(text_px(12.))
        .cursor_pointer()
        .child(label);
    match tone {
        Tone::Plain => button
            .px(px(11.))
            .py(reach(5., 9.))
            .border_color(color::edge_strong())
            .text_color(color::ink_muted())
            .hover(|button| button.bg(color::hover()).text_color(color::ink())),
        Tone::Danger => button
            .px(px(11.))
            .py(reach(5., 9.))
            .border_color(color::danger().opacity(0.4))
            .text_color(color::danger())
            .hover(|button| button.bg(color::danger().opacity(0.1))),
        Tone::Primary => button
            .px(px(12.))
            .py(reach(5., 9.))
            .border_color(color::accent().opacity(0.6))
            .bg(color::accent().opacity(0.15))
            .font_weight(FontWeight::MEDIUM)
            .text_color(color::ink())
            .hover(|button| button.bg(color::accent().opacity(0.25))),
        Tone::Solid => button
            .px(px(12.))
            .py(reach(5., 9.))
            .border_color(color::accent())
            .bg(color::accent())
            .font_weight(FontWeight::MEDIUM)
            .text_color(color::accent_ink())
            .hover(|button| button.opacity(0.9)),
    }
}

/// A button with no edge, for what is there beside the main thing to do.
pub fn quiet(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Stateful<Div> {
    button(id, label, Tone::Plain).border_color(transparent_black())
}

/// A button that cannot be pressed now: faded, with no pointer; the caller leaves its click off. One that is filled
/// loses its colour instead, which faded would only look dirty.
pub fn disabled(mut button: Stateful<Div>) -> Stateful<Div> {
    let filled = button.style().background.is_some() && button.style().text.color.is_some();
    match filled {
        true => button
            .bg(color::selected())
            .border_color(transparent_black())
            .text_color(color::ink_faint())
            .cursor_default(),
        false => button.opacity(0.4).cursor_default(),
    }
}

/// Something to do to the row it is in, as an icon; `hint` says what.
pub fn row_action(
    id: impl Into<ElementId>,
    icon: &'static str,
    hint: impl Into<SharedString>,
    danger: bool,
) -> Stateful<Div> {
    const GROUP: &str = "row-action";
    let mark = svg()
        .path(icon)
        .size(icon_px(if touch() { 16. } else { 14. }))
        .text_color(color::ink_muted())
        .group_hover(GROUP, move |mark| {
            mark.text_color(if danger { color::danger() } else { color::ink() })
        });
    let action = div()
        .id(id)
        .group(GROUP)
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .size(reach(22., 32.))
        .rounded(corner_px(6.))
        .cursor_pointer()
        .hover(|action| action.bg(color::selected()))
        .child(mark);
    hinted(action, hint)
}

/// An on and off switch, the web app's toggle track; the caller adds what a click does.
pub fn toggle(id: impl Into<ElementId>, on: bool) -> Stateful<Div> {
    let track = div().relative().size_full().rounded_full().border_1();
    let track = motion::switch(track, "track", (None, on), |track, at| {
        let knob = div()
            .absolute()
            .top(px(2.))
            .left(px(2. + 14. * at))
            .size(px(14.))
            .rounded_full()
            .bg(motion::mix(color::ink_muted(), color::accent_ink(), at));
        track
            .border_color(motion::mix(color::edge_strong(), color::accent(), at))
            .bg(motion::mix(color::field(), color::accent(), at))
            .child(knob)
    });
    div()
        .id(id)
        .flex_shrink_0()
        .w(px(34.))
        .h(px(20.))
        .cursor_pointer()
        .child(track)
}

/// Lets a finger held on `row` open what a right click on it does.
pub fn held(row: Stateful<Div>) -> Stateful<Div> {
    if !touch() {
        return row;
    }
    pressed_long(row, |position, window, cx| {
        let press = MouseDownEvent {
            button: MouseButton::Right,
            position,
            click_count: 1,
            ..Default::default()
        };
        window.dispatch_event(PlatformInput::MouseDown(press), cx);
    })
}

/// Runs `act` with where a finger is once it has been held on `row`.
pub fn pressed_long(row: Stateful<Div>, act: impl Fn(Point<Pixels>, &mut Window, &mut App) + 'static) -> Stateful<Div> {
    let act = Rc::new(act);
    let listen = canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |_, hitbox, window, _| {
            let act = act.clone();
            window.on_mouse_event(move |event: &LongPressEvent, phase, window, cx| {
                let begins = phase.bubble() && matches!(event.phase, TouchPhase::Started);
                if !begins || !hitbox.is_hovered(window) {
                    return;
                }
                window.prevent_default();
                cx.stop_propagation();
                let (act, position) = (act.clone(), event.start_position);
                window.defer(cx, move |window, cx| act(position, window, cx));
            });
        },
    );
    row.child(listen.absolute().size_full())
}

/// `element` saying `text` when the pointer rests on it.
pub fn hinted(element: Stateful<Div>, text: impl Into<SharedString>) -> Stateful<Div> {
    let text = text.into();
    element.tooltip(move |window, cx| {
        let text = text.clone();
        Tooltip::element(move |_, _| div().max_w(px(360.)).child(text.clone())).build(window, cx)
    })
}
