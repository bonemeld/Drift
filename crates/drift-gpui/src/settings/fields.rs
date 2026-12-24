//! Text boxes in Settings: one that saves what is typed when it is left, and one that holds a draft for a button.

use std::rc::Rc;

use gpui_kit::component::Sizable as _;
use gpui_kit::component::input::{Enter, Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, FontWeight, InteractiveElement as _, IntoElement as _,
    ParentElement as _, SharedString, Styled as _, Window, div, prelude::FluentBuilder as _,
};

use super::rows;
use crate::app::Shell;
use crate::design::{color, corner_px, px, text_px, type_};
use crate::i18n::t;

/// What saving a box's text does.
pub type Save = Rc<dyn Fn(&mut Shell, String, &mut Context<Shell>)>;

/// How a box looks: its width, or as wide as its row when none, what it says while empty, and its face.
#[derive(Clone, Default)]
pub struct Look {
    pub width: Option<f32>,
    pub placeholder: SharedString,
    pub code: bool,
    pub masked: bool,
    /// A saved box hands on every change as it is typed, spaces and all.
    pub live: bool,
    /// What a draft starts with.
    pub start: SharedString,
}

/// `input` drawn as a field let into the panel.
pub fn boxed(input: &Entity<InputState>, look: &Look) -> AnyElement {
    rows::field(div())
        .min_w_0()
        .map(|field| match look.width {
            Some(width) => field.w(px(width)).flex_shrink_0(),
            None => field.flex_1(),
        })
        .rounded(corner_px(7.))
        .text_size(text_px(12.5))
        .when(look.code, |field| field.font_family(type_::code_font()))
        .child(Input::new(input).appearance(false).small())
        .into_any_element()
}

fn typed(look: &Look, window: &mut Window, cx: &mut Context<InputState>) -> InputState {
    let mut input = InputState::new(window, cx)
        .masked(look.masked)
        .placeholder(look.placeholder.clone());
    if !look.start.is_empty() {
        input.set_value(look.start.clone(), window, cx);
    }
    input
}

struct Saved {
    input: Entity<InputState>,
    /// The value the settings hold, as last drawn.
    given: String,
    /// What was last saved or given, so leaving an unchanged box saves nothing.
    kept: String,
    save: Save,
}

/// A box showing `given`, saved on Enter or when it is left. It changes under the keyboard only when `given` does.
pub fn saved(
    id: impl Into<SharedString>,
    (given, look): (&str, Look),
    save: Save,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let (shell, live) = (cx.weak_entity(), look.live);
    let state = window.use_keyed_state(id.into(), cx, |window, cx| {
        let input = cx.new(|cx| {
            let mut input = typed(&look, window, cx);
            input.set_value(given.to_string(), window, cx);
            input
        });
        cx.subscribe(&input, move |saved: &mut Saved, input, event: &InputEvent, cx| {
            let value = match event {
                InputEvent::Change if live => input.read(cx).value().to_string(),
                InputEvent::PressEnter { .. } | InputEvent::Blur if !live => text(&input, cx),
                _ => return,
            };
            if value != saved.kept {
                saved.kept = value.clone();
                let save = saved.save.clone();
                shell.update(cx, |shell, cx| save(shell, value, cx)).ok();
            }
        })
        .detach();
        Saved {
            input,
            given: given.to_string(),
            kept: given.to_string(),
            save: save.clone(),
        }
    });
    let input = state.update(cx, |saved, cx| {
        saved.save = save;
        if saved.given != given {
            saved.given = given.to_string();
            saved.kept = given.to_string();
            // A live box already holds what it handed on; setting it again would move the cursor.
            if saved.input.read(cx).value() != given {
                fill(&saved.input, given, window, cx);
            }
        }
        saved.input.clone()
    });
    boxed(&input, &look)
}

struct Area {
    input: Entity<TextareaState>,
    save: Save,
}

/// A box in the code font, starting as `given` and handing on every change; `lines` is its least and greatest height.
pub fn area(
    id: impl Into<SharedString>,
    (given, placeholder, lines): (&str, &'static str, (usize, usize)),
    save: Save,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let shell = cx.weak_entity();
    let state = window.use_keyed_state(id.into(), cx, |window, cx| {
        let input = cx.new(|cx| {
            let mut input = TextareaState::new(window, cx)
                .auto_grow(lines.0, lines.1)
                .placeholder(placeholder);
            input.set_value(given.to_string(), window, cx);
            input
        });
        cx.subscribe(&input, move |area: &mut Area, input, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                let (save, text) = (area.save.clone(), input.read(cx).value().to_string());
                shell.update(cx, |shell, cx| save(shell, text, cx)).ok();
            }
        })
        .detach();
        Area { input, save }
    });
    let input = state.read(cx).input.clone();
    rows::field(div())
        .rounded(corner_px(6.))
        .text_size(text_px(12.))
        .font_family(type_::code_font())
        .child(Textarea::new(&input).appearance(false))
        .into_any_element()
}

/// A label over what it names; a required one has a star.
pub fn labelled(label: &'static str, required: bool, child: AnyElement) -> AnyElement {
    let star = required.then(|| div().text_color(color::ink_faint()).child("*"));
    div()
        .flex()
        .flex_col()
        .gap(px(6.))
        .child(
            div()
                .flex()
                .gap(px(4.))
                .text_size(text_px(12.5))
                .font_weight(FontWeight::MEDIUM)
                .child(t(label))
                .children(star),
        )
        .child(child)
        .into_any_element()
}

/// Boxes and buttons on a line of their own.
pub fn line(children: impl IntoIterator<Item = AnyElement>) -> AnyElement {
    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .children(children)
        .into_any_element()
}

/// The box `id` names, kept as long as it is drawn.
pub fn draft(
    id: impl Into<SharedString>,
    look: &Look,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> Entity<InputState> {
    window.use_keyed_state(id.into(), cx, |window, cx| typed(look, window, cx))
}

/// What a draft holds, trimmed.
pub fn text(input: &Entity<InputState>, cx: &App) -> String {
    input.read(cx).value().trim().to_string()
}

pub fn clear(input: &Entity<InputState>, window: &mut Window, cx: &mut App) {
    fill(input, "", window, cx);
}

pub fn fill(input: &Entity<InputState>, text: &str, window: &mut Window, cx: &mut App) {
    input.update(cx, |input, cx| input.set_value(text.to_string(), window, cx));
}

/// What a form's button does, and Enter in any of its boxes.
pub type Submit = Rc<dyn Fn(&mut Shell, &mut Window, &mut Context<Shell>)>;

/// Boxes and their button in a line; Enter in a box submits.
pub fn form(children: impl IntoIterator<Item = AnyElement>, submit: Submit, cx: &mut Context<Shell>) -> AnyElement {
    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .capture_action(cx.listener(move |shell, _: &Enter, window, cx| submit(shell, window, cx)))
        .children(children)
        .into_any_element()
}
