//! Appearance: the base the window is drawn in, its accent, and the face the interface is set in.

use std::rc::Rc;

use gpui_kit::{
    AnyElement, Context, FontWeight, InteractiveElement as _, IntoElement as _, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, div, prelude::FluentBuilder as _, relative, rgb,
};

use super::colors::{Colors, customised};
use super::fields::Save;
use super::{fonts, rows};
use crate::app::Shell;
use crate::design::color::{self, ACCENTS, BASES};
use crate::design::{Corners, ICONS, Sizes, TEXT, ZOOM, control, corner_px, px, settled, slim, text_px, type_};
use crate::i18n::{find, t};

/// The row choosing the font of the interface, or of code.
pub fn face_row(shell: &Shell, code: bool, window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    let (id, named, now, default) = match code {
        true => ("code-font", "font", &shell.prefs.code_font, type_::CODE_FONT),
        false => ("ui-font", "uiFont", &shell.prefs.ui_font, type_::UI_FONT),
    };
    let save: Save = Rc::new(move |shell, font, cx| {
        let font = (!font.is_empty()).then_some(font);
        shell.prefs.update(|prefs| match code {
            true => prefs.code_font = font,
            false => prefs.ui_font = font,
        });
        shell.restyle(cx);
    });
    let kind = fonts::Use {
        default: default.into(),
        code,
    };
    let control = fonts::pick(id, (now.as_deref().unwrap_or_default(), kind), save, window, cx);
    let copy = |part: &str| said(&format!("settings.general.row.{named}.{part}"));
    rows::row(format!("{id}-row"), copy("title"), copy("description"))
        .child(control)
        .into_any_element()
}

fn said(key: &str) -> SharedString {
    find(key).map_or_else(|| key.to_string().into(), Into::into)
}

pub fn render(shell: &Shell, colors: &Colors, window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    let own = customised(shell).then(|| colors.palette(shell, cx));
    let mut personal = colors.backdrop(shell, cx);
    personal.push(corners(shell, cx));
    let face = face_row(shell, false, window, cx);
    div()
        .flex()
        .flex_col()
        .gap(px(rows::APART))
        .child(rows::group(
            t("settings.general.row.theme.title"),
            [gallery(shell, cx)].into_iter().chain(own),
        ))
        .child(rows::group(t("drift.accent.title"), [accents(shell, colors, cx)]))
        .child(rows::group(t("drift.settings.typography"), [face]))
        .child(rows::group(t("drift.textSize.title"), sizes(shell, cx)))
        .child(rows::group(t("drift.personalize.title"), personal))
        .child(super::thinking::render(&shell.prefs.look, window, cx))
        .child(super::thinking::cards(&shell.prefs.cards, cx))
        .child(super::splash::render(&shell.prefs.splash, window, cx))
        .into_any_element()
}

type Scale = fn(&mut Sizes) -> &mut f32;

/// How large each area is, the whole interface first.
fn sizes(shell: &Shell, cx: &mut Context<Shell>) -> Vec<AnyElement> {
    let scales: [(&str, (f32, f32), Scale); 7] = [
        ("interface", ZOOM, |sizes| &mut sizes.zoom),
        ("ui", TEXT, |sizes| &mut sizes.interface),
        ("conversation", TEXT, |sizes| &mut sizes.conversation),
        ("sidebar", TEXT, |sizes| &mut sizes.sidebar),
        ("composer", TEXT, |sizes| &mut sizes.composer),
        ("settings", TEXT, |sizes| &mut sizes.settings),
        ("icons", ICONS, |sizes| &mut sizes.icons),
    ];
    scales
        .into_iter()
        .map(|(name, range, scale)| {
            let now = *scale(&mut shell.prefs.sizes.clone());
            let step = Rc::new(move |shell: &mut Shell, by: Option<f32>, cx: &mut Context<Shell>| {
                shell.resize(
                    |sizes| {
                        let size = scale(sizes);
                        *size = by.map_or(1., |by| settled(*size + by, range));
                    },
                    cx,
                );
            });
            let title = format!("drift.textSize.{name}");
            let description = said(&format!("{title}.description"));
            rows::row(format!("size-{name}"), said(&title), description)
                .child(rows::stepper(name, now, range, step, cx))
                .into_any_element()
        })
        .collect()
}

fn corners(shell: &Shell, cx: &mut Context<Shell>) -> AnyElement {
    let kinds = [
        ("sharp", Corners::Sharp),
        ("default", Corners::Default),
        ("round", Corners::Round),
    ];
    let options = kinds.map(|(key, _)| (key.into(), said(&format!("drift.corners.{key}"))));
    let now = kinds.iter().find(|(_, kind)| *kind == shell.prefs.sizes.corners);
    let pick: rows::Pick = Rc::new(move |shell, key, cx| {
        if let Some((_, kind)) = kinds.iter().find(|(known, _)| *known == key) {
            shell.resize(|sizes| sizes.corners = *kind, cx);
        }
    });
    rows::row("corners", t("drift.corners.title"), t("drift.corners.description"))
        .child(rows::segmented(
            "corners",
            options.to_vec(),
            now.map_or("default", |(key, _)| key),
            pick,
            cx,
        ))
        .into_any_element()
}

/// Every base as a small window in its own colours and the chosen accent.
fn gallery(shell: &Shell, cx: &mut Context<Shell>) -> AnyElement {
    let accent = shell.prefs.accent.as_deref();
    let cards = color::bases().map(|(id, tokens)| {
        let on = shell.theme == id || (shell.theme.is_empty() && id == BASES[0].id);
        let window = div()
            .flex()
            .h(px(64.))
            .bg(rgb(tokens.bg))
            .child(div().w(px(28.)).h_full().bg(rgb(tokens.sidebar)))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .gap(px(6.))
                    .p(px(8.))
                    .child(
                        div()
                            .h(px(6.))
                            .w(px(56.))
                            .rounded(corner_px(3.))
                            .bg(rgb(tokens.ink_muted)),
                    )
                    .child(
                        div()
                            .h(px(6.))
                            .w(px(40.))
                            .rounded(corner_px(3.))
                            .bg(rgb(tokens.ink_faint)),
                    )
                    .child(
                        div()
                            .mt_auto()
                            .h(px(10.))
                            .w(px(28.))
                            .rounded(corner_px(3.))
                            .bg(rgb(color::accent_for(&tokens, accent))),
                    ),
            );
        let name = said(&format!("drift.theme.{}", id.trim_start_matches("drift-")));
        div()
            .id(SharedString::from(format!("theme-{id}")))
            .w(px(120.))
            // Two beside each other, over the whole of a phone's width.
            .when(slim(), |card| card.w(relative(0.48)))
            .overflow_hidden()
            .rounded(corner_px(8.))
            .border_2()
            .border_color(if on { color::accent() } else { color::edge() })
            .cursor_pointer()
            .on_click(cx.listener(move |shell, _, _, cx| shell.set_theme(id.to_string(), cx)))
            .child(window)
            .child(
                div()
                    .px(px(8.))
                    .py(px(6.))
                    .text_size(text_px(12.))
                    .when(on, |label| label.font_weight(FontWeight::MEDIUM))
                    .child(name),
            )
    });
    div()
        .flex()
        .flex_wrap()
        .gap(px(10.))
        .p(px(rows::EDGE))
        .children(cards)
        .into_any_element()
}

/// Auto, which is the base's own, then every named accent and one of the user's own.
fn accents(shell: &Shell, colors: &Colors, cx: &mut Context<Shell>) -> AnyElement {
    let tokens = color::base(&shell.theme);
    let chosen = shell.prefs.accent.clone().unwrap_or_default();
    let own = chosen.starts_with('#');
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
        .p(px(rows::EDGE))
        .child(
            div()
                .text_size(text_px(12.))
                .text_color(color::ink_muted())
                .child(t("drift.accent.description")),
        )
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(8.))
                .children(dots)
                .child(colors.accent(own)),
        )
        .into_any_element()
}
