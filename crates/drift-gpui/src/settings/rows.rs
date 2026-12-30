//! The pieces every settings section is built from: titled groups of rows, each a title and description with its
//! control on the right; switches, dropdowns and segmented choices that save as they change.

use std::rc::Rc;

use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::Button;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::{
    AnyElement, App, Context, Div, FontWeight, Hsla, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, Stateful, StatefulInteractiveElement as _, Styled as _, WeakEntity, div, prelude::FluentBuilder as _,
    svg,
};

use crate::app::Shell;
use crate::design::{color, control, corner_px, icon_px, motion, px, reach, slim, text_px, touch};
use crate::i18n::t;

/// How far what a group holds stays from its card's sides.
pub const EDGE: f32 = 18.;
/// Between one titled block and the next.
pub const APART: f32 = 28.;
/// The one width every dropdown takes, so a column of them lines up.
pub const PICKER_WIDTH: f32 = 208.;
/// How tall every control on a row is.
const CONTROL: f32 = 30.;
/// A dropdown with more options than this scrolls, this tall.
const LONG: usize = 12;
const LONG_HEIGHT: f32 = 320.;

/// What a control does to the settings when changed.
pub type Change = Rc<dyn Fn(&mut Shell, &mut Context<Shell>)>;
/// What picking one of a dropdown's or a segmented control's options does, given its key.
pub type Pick = Rc<dyn Fn(&mut Shell, &str, &mut Context<Shell>)>;

/// Draws `control` as a field let into the panel, which its own edge colour would not set apart.
pub fn field<E: gpui_kit::Styled>(control: E) -> E {
    control.bg(color::field()).border_1().border_color(color::edge_strong())
}

/// Something opened by a click, drawn as every other control of a row.
pub fn boxed<E: gpui_kit::Styled>(control: E) -> E {
    field(control).h(px(CONTROL)).rounded(corner_px(7.))
}

/// A plain button with an edge that shows on the panel, as tall as every other control of a row.
pub fn button(id: impl Into<SharedString>, label: impl Into<SharedString>) -> Stateful<Div> {
    control::button(id.into(), label, control::Tone::Plain)
        .h(reach(CONTROL, 38.))
        .py_0()
        .rounded(corner_px(7.))
        .border_color(color::edge_strong())
}

/// A word beside a title, `tinted` to stand out.
pub fn badge(text: impl Into<SharedString>, ink: Hsla, tinted: bool) -> AnyElement {
    div()
        .flex_shrink_0()
        .rounded_full()
        .border_1()
        .border_color(if tinted {
            ink.opacity(0.35)
        } else {
            color::edge_strong()
        })
        .when(tinted, |badge| badge.bg(ink.opacity(0.1)))
        .px(px(8.))
        .py(px(2.))
        .text_size(text_px(11.))
        .text_color(ink)
        .child(text.into())
        .into_any_element()
}

/// What names a block, over it.
pub fn heading(title: impl Into<SharedString>) -> Div {
    div()
        .px(px(2.))
        .text_size(text_px(14.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(color::ink())
        .child(title.into())
}

/// The panel rows lie on; it cuts off the line under the last one.
pub fn card(rows: impl IntoIterator<Item = AnyElement>) -> Div {
    div()
        .overflow_hidden()
        .rounded(corner_px(10.))
        .border_1()
        .border_color(color::edge())
        .bg(color::card())
        .child(div().flex().flex_col().mb(px(-1.)).children(rows))
}

/// A titled block of rows.
pub fn group(title: impl Into<SharedString>, rows: impl IntoIterator<Item = AnyElement>) -> AnyElement {
    group_with(title, None, rows)
}

/// A titled block of rows with a control beside its title.
pub fn group_with(
    title: impl Into<SharedString>,
    action: Option<AnyElement>,
    rows: impl IntoIterator<Item = AnyElement>,
) -> AnyElement {
    let heading = heading(title);
    div()
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .min_h(px(30.))
                .mb(px(8.))
                .child(heading)
                .children(action),
        )
        .child(card(rows))
        .into_any_element()
}

/// `group` with small print under its card.
pub fn noted(group: AnyElement, text: impl Into<SharedString>) -> AnyElement {
    let note = div()
        .mt(px(8.))
        .px(px(2.))
        .text_size(text_px(12.))
        .line_height(text_px(17.))
        .text_color(color::ink_faint())
        .child(text.into());
    div().child(group).child(note).into_any_element()
}

/// A title and description on the left with `control` on the right.
pub fn row(
    id: impl Into<SharedString>,
    title: impl Into<SharedString>,
    description: impl Into<SharedString>,
) -> Stateful<Div> {
    row_with(id, None, (title.into(), description.into()))
}

/// A row with a picture before its title.
pub fn row_with(
    id: impl Into<SharedString>,
    picture: Option<AnyElement>,
    (title, description): (SharedString, SharedString),
) -> Stateful<Div> {
    div()
        .id(id.into())
        .flex()
        .items_center()
        .gap(px(24.))
        .when(slim(), |row| row.flex_wrap().gap_x(px(16.)).gap_y(px(8.)))
        .min_h(px(60.))
        .px(px(EDGE))
        .py(px(13.))
        .border_b_1()
        .border_color(color::edge().opacity(0.7))
        .children(picture)
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w(px(if slim() { 200. } else { 0. }))
                .child(
                    div()
                        .text_size(text_px(13.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(color::ink())
                        .child(title),
                )
                .when(!description.is_empty(), |copy| {
                    copy.child(
                        div()
                            .mt(px(3.))
                            .max_w(px(680.))
                            .text_size(text_px(12.))
                            .line_height(text_px(18.))
                            .text_color(color::ink_faint())
                            .child(description),
                    )
                }),
        )
}

/// A row the whole of which switches `on`; a disabled one is faded and does nothing.
pub fn switch(
    id: &str,
    copy: (SharedString, SharedString),
    on: Option<bool>,
    change: Change,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let enabled = on.is_some();
    row(id.to_string(), copy.0, copy.1)
        .when(enabled, |row| {
            row.cursor_pointer()
                .hover(|row| row.bg(color::hover()))
                .on_click(cx.listener(move |shell, _, _, cx| change(shell, cx)))
        })
        .when(!enabled, |row| row.opacity(0.5))
        .child(control::toggle(format!("{id}-switch"), on.unwrap_or(false)))
        .into_any_element()
}

/// What an option looks like, by its key and where it is drawn.
pub type Picture = Rc<dyn Fn(&str, &str) -> AnyElement>;

/// A dropdown's options by key, one with no key a heading over those after it. It shows the selected one's label, or
/// `label` when given.
pub struct Dropdown {
    pub options: Vec<(SharedString, SharedString)>,
    pub selected: Vec<SharedString>,
    pub label: Option<SharedString>,
    /// Drawn before each option's label, and before the shown one.
    pub picture: Option<Picture>,
    /// Whether an option is on, for a menu to pick several from: it stays open, ticking them as they are picked.
    pub several: Option<IsOn>,
    pub width: f32,
}

pub type IsOn = Rc<dyn Fn(&Shell, &str) -> bool>;

impl Default for Dropdown {
    fn default() -> Self {
        Self {
            options: Vec::new(),
            selected: Vec::new(),
            label: None,
            picture: None,
            several: None,
            width: PICKER_WIDTH,
        }
    }
}

impl Dropdown {
    /// One choice of several, showing the chosen one's label.
    pub fn one(options: Vec<(SharedString, SharedString)>, selected: impl Into<SharedString>) -> Self {
        Self {
            options,
            selected: vec![selected.into()],
            ..Self::default()
        }
    }
}

pub fn dropdown(id: &str, dropdown: Dropdown, pick: Pick, cx: &mut Context<Shell>) -> AnyElement {
    let shown = dropdown.label.clone().unwrap_or_else(|| {
        dropdown
            .options
            .iter()
            .find(|(key, _)| dropdown.selected.contains(key))
            .map_or_else(SharedString::default, |(_, label)| label.clone())
    });
    let Dropdown {
        options,
        selected,
        picture,
        several,
        width,
        ..
    } = dropdown;
    let shell = cx.weak_entity();
    let drawn = picture.as_ref().zip(selected.first());
    let drawn = drawn.map(|(picture, key)| picture(key, "shown"));
    boxed(Button::new(SharedString::from(id.to_string())).outline())
        .small()
        .px(px(10.))
        .w(px(width))
        .accessibility_label(shown.clone())
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .min_w_0()
                .text_size(text_px(12.))
                .children(drawn)
                .child(div().min_w_0().truncate().child(shown)),
        )
        .dropdown_caret(true)
        .dropdown_menu_with_anchor(gpui_kit::Anchor::TopRight, move |menu, _, _| {
            let menu = match options.len() > LONG {
                true => menu.scrollable(true).max_h(px(LONG_HEIGHT)),
                false => menu,
            };
            options.iter().fold(menu.min_w(px(width)), |menu, (key, label)| {
                if key.is_empty() {
                    return menu.label(label.clone());
                }
                let (key, pick, shell) = (key.clone(), pick.clone(), shell.clone());
                if let Some(is_on) = &several {
                    return menu.item(ticked(label.clone(), key, is_on.clone(), pick, shell));
                }
                let item = option(label.clone(), key.clone(), picture.clone())
                    .checked(selected.contains(&key))
                    .on_click(move |_, _, cx| {
                        shell.update(cx, |shell, cx| pick(shell, &key, cx)).ok();
                    });
                menu.item(item)
            })
        })
        .into_any_element()
}

/// A line of a dropdown that stays open when it is pressed. From the keyboard it is picked and the menu closes.
fn ticked(label: SharedString, key: SharedString, is_on: IsOn, pick: Pick, shell: WeakEntity<Shell>) -> PopupMenuItem {
    let (seen, asked) = (shell.clone(), key.clone());
    let change = Rc::new(move |cx: &mut App| {
        shell.update(cx, |shell, cx| pick(shell, &key, cx)).ok();
    });
    let (name, pressed) = (label.clone(), change.clone());
    PopupMenuItem::element(move |_, cx| {
        let on = seen.read_with(cx, |shell, _| is_on(shell, &asked)).unwrap_or(false);
        let pressed = pressed.clone();
        div()
            .id(name.clone())
            .flex_1()
            .mx(px(-8.))
            .px(px(8.))
            .py(px(if touch() { 9. } else { 3. }))
            .flex()
            .items_center()
            .gap(px(8.))
            .child(
                svg()
                    .path("icons/check.svg")
                    .size(icon_px(14.))
                    .flex_shrink_0()
                    .text_color(color::ink().opacity(if on { 1. } else { 0. })),
            )
            .child(name.clone())
            .on_click(move |_, window, cx| {
                cx.stop_propagation();
                pressed(cx);
                window.refresh();
            })
    })
    .accessibility_label(label)
    .on_click(move |_, _, cx| change(cx))
}

/// A line of a dropdown, with its picture when it has one.
fn option(label: SharedString, key: SharedString, picture: Option<Picture>) -> PopupMenuItem {
    let Some(picture) = picture else {
        return crate::menus::entry(label);
    };
    PopupMenuItem::element(move |_, _| {
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .py(px(if touch() { 9. } else { 0. }))
            .child(picture(&key, "option"))
            .child(label.clone())
    })
}

/// Options side by side, `selected` lit.
pub fn segmented(
    id: &str,
    options: Vec<(SharedString, SharedString)>,
    selected: &str,
    pick: Pick,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let buttons = options.into_iter().map(|(key, label)| {
        let on = key.as_ref() == selected;
        let pick = pick.clone();
        let button = div()
            .id(SharedString::from(format!("{id}-{key}")))
            .px(px(10.))
            .py(px(4.))
            .rounded(corner_px(5.))
            .text_size(text_px(12.))
            .cursor_pointer()
            .text_color(if on { color::ink() } else { color::ink_muted() })
            .when(!on, |button| button.hover(|button| button.text_color(color::ink())))
            .child(label);
        let lit = SharedString::from(format!("{id}-{key}-lit"));
        let button = button.on_click(cx.listener(move |shell, _, _, cx| pick(shell, &key, cx)));
        motion::switch(button, lit, (None, on), |button, at| {
            button.bg(color::selected().opacity(at))
        })
    });
    field(div())
        .flex()
        .gap(px(2.))
        .p(px(2.))
        .rounded(corner_px(7.))
        .children(buttons)
        .into_any_element()
}

/// What a stepper does: changes the size by this much, or puts it back.
pub type Step = Rc<dyn Fn(&mut Shell, Option<f32>, &mut Context<Shell>)>;

/// A size as a percentage between a minus and a plus; clicking the percentage puts it back to 100%.
pub fn stepper(id: &str, now: f32, (least, most): (f32, f32), step: Step, cx: &mut Context<Shell>) -> AnyElement {
    let button = |what: &str, by: Option<f32>, usable: bool, cx: &mut Context<Shell>| {
        let step = step.clone();
        div()
            .id(SharedString::from(format!("{id}-{what}")))
            .flex()
            .items_center()
            .justify_center()
            .h(px(24.))
            .min_w(px(26.))
            .rounded(corner_px(5.))
            .text_size(text_px(12.))
            .text_color(color::ink_muted())
            .when(!usable, |button| button.opacity(0.4))
            .when(usable, |button| {
                button
                    .cursor_pointer()
                    .hover(|button| button.bg(color::hover()).text_color(color::ink()))
                    .on_click(cx.listener(move |shell, _, _, cx| step(shell, by, cx)))
            })
    };
    let sign = |icon: &'static str| svg().path(icon).size(icon_px(12.)).text_color(color::ink_muted());
    let shown = button("reset", None, now != 1., cx)
        .w(px(48.))
        .opacity(1.)
        .child(format!("{:.0}%", now * 100.));
    field(div())
        .flex()
        .items_center()
        .p(px(2.))
        .rounded(corner_px(7.))
        .child(button("less", Some(-0.1), now > least + 0.01, cx).child(sign("icons/minus.svg")))
        .child(control::hinted(shown, t("drift.textSize.reset")))
        .child(button("more", Some(0.1), now < most - 0.01, cx).child(sign("icons/plus.svg")))
        .into_any_element()
}
