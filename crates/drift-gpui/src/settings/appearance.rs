//! Appearance: the base the window is drawn in, its accent, and the face the interface is set in.

use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::{
    AnyElement, AppContext as _, Context, Entity, FontWeight, InteractiveElement as _, IntoElement as _,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, Window, div,
    prelude::FluentBuilder as _, px, rgb,
};

use super::rows;
use crate::app::Shell;
use crate::design::color::{self, ACCENTS, BASES};
use crate::design::{control, type_};
use crate::i18n::{find, t};

/// The face being typed, saved on Enter or when the box loses focus.
pub struct Faces {
    ui: Entity<InputState>,
    _saving: Subscription,
}

impl Faces {
    pub fn new(current: Option<&str>, window: &mut Window, cx: &mut Context<Shell>) -> Self {
        let ui = cx.new(|cx| {
            let mut input = InputState::new(window, cx).placeholder(type_::UI_FONT);
            input.set_value(current.unwrap_or_default().to_string(), window, cx);
            input
        });
        let saving = cx.subscribe(&ui, |shell, input, event: &InputEvent, cx| {
            if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                let face = input.read(cx).value().trim().to_string();
                shell
                    .prefs
                    .update(|prefs| prefs.ui_font = (!face.is_empty()).then_some(face));
                shell.restyle(cx);
            }
        });
        Self { ui, _saving: saving }
    }
}

fn said(key: &str) -> SharedString {
    find(key).map_or_else(|| key.to_string().into(), Into::into)
}

pub fn render(shell: &Shell, faces: &Faces, cx: &mut Context<Shell>) -> AnyElement {
    let face = rows::row(
        "ui-font",
        t("settings.general.row.uiFont.title"),
        t("settings.general.row.uiFont.description"),
    )
    .child(
        div()
            .w(px(208.))
            .rounded(px(6.))
            .border_1()
            .border_color(color::edge())
            .px(px(8.))
            .text_size(px(12.))
            .child(Input::new(&faces.ui).appearance(false)),
    );
    div()
        .flex()
        .flex_col()
        .gap(px(20.))
        .child(rows::group(t("settings.general.row.theme.title"), [gallery(shell, cx)]))
        .child(rows::group(t("drift.accent.title"), [accents(shell, cx)]))
        .child(rows::group(t("drift.settings.typography"), [face.into_any_element()]))
        .into_any_element()
}

/// Every base as a small window in its own colours and the chosen accent.
fn gallery(shell: &Shell, cx: &mut Context<Shell>) -> AnyElement {
    let accent = shell.prefs.accent.as_deref();
    let cards = BASES.iter().map(|base| {
        let tokens = base.tokens;
        let on = shell.theme == base.id || (shell.theme.is_empty() && base.id == BASES[0].id);
        let id = base.id;
        let window = div()
            .flex()
            .h(px(64.))
            .bg(rgb(tokens.bg))
            .child(div().w(px(36.)).h_full().bg(rgb(tokens.sidebar)))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .gap(px(6.))
                    .p(px(8.))
                    .child(div().h(px(6.)).w(px(56.)).rounded(px(3.)).bg(rgb(tokens.ink_muted)))
                    .child(div().h(px(6.)).w(px(40.)).rounded(px(3.)).bg(rgb(tokens.ink_faint)))
                    .child(
                        div()
                            .mt_auto()
                            .h(px(10.))
                            .w(px(28.))
                            .rounded(px(3.))
                            .bg(rgb(color::accent_for(&tokens, accent))),
                    ),
            );
        let name = said(&format!("drift.theme.{}", id.trim_start_matches("drift-")));
        div()
            .id(SharedString::from(format!("theme-{id}")))
            .w(px(148.))
            .overflow_hidden()
            .rounded(px(8.))
            .border_2()
            .border_color(if on { color::accent() } else { color::edge() })
            .cursor_pointer()
            .on_click(cx.listener(move |shell, _, _, cx| shell.set_theme(id.to_string(), cx)))
            .child(window)
            .child(
                div()
                    .px(px(8.))
                    .py(px(6.))
                    .text_size(px(12.))
                    .when(on, |label| label.font_weight(FontWeight::MEDIUM))
                    .child(name),
            )
    });
    div()
        .flex()
        .flex_wrap()
        .gap(px(12.))
        .py(px(12.))
        .children(cards)
        .into_any_element()
}

/// Auto, which is the base's own, then every named accent.
fn accents(shell: &Shell, cx: &mut Context<Shell>) -> AnyElement {
    let tokens = color::base(&shell.theme);
    let chosen = shell.prefs.accent.clone().unwrap_or_default();
    let swatch = |key: &'static str, shade: u32, cx: &mut Context<Shell>| {
        let on = chosen == key;
        let label = said(&format!("drift.accent.{}", if key.is_empty() { "auto" } else { key }));
        let dot = div()
            .id(SharedString::from(format!(
                "accent-{}",
                if key.is_empty() { "auto" } else { key }
            )))
            .size(px(28.))
            .rounded_full()
            .border_2()
            .border_color(if on { color::ink() } else { color::edge() })
            .p(px(3.))
            .cursor_pointer()
            .child(div().size_full().rounded_full().bg(rgb(shade)))
            .on_click(cx.listener(move |shell, _, _, cx| {
                shell
                    .prefs
                    .update(|prefs| prefs.accent = (!key.is_empty()).then(|| key.to_string()));
                shell.restyle(cx);
            }));
        control::hinted(dot, label)
    };
    let mut dots = vec![swatch("", tokens.accent, cx)];
    for (name, dark, light) in ACCENTS {
        dots.push(swatch(name, if tokens.dark { dark } else { light }, cx));
    }
    div()
        .flex()
        .flex_col()
        .gap(px(10.))
        .py(px(12.))
        .child(
            div()
                .text_size(px(12.))
                .text_color(color::ink_muted())
                .child(t("drift.accent.description")),
        )
        .child(div().flex().flex_wrap().gap(px(8.)).children(dots))
        .into_any_element()
}
