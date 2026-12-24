//! Appearance: the base the window is drawn in, its accent, and the face the interface is set in.

use std::rc::Rc;

use gpui_kit::component::Sizable as _;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::{
    AnyElement, AppContext as _, Context, Entity, FontWeight, InteractiveElement as _, IntoElement as _,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, Window, div,
    prelude::FluentBuilder as _, rgb,
};

use super::colors::{Colors, customised};
use super::rows;
use crate::app::Shell;
use crate::design::color::{self, ACCENTS, BASES};
use crate::design::{Corners, ICONS, Sizes, TEXT, ZOOM, control, corner_px, px, settled, text_px, type_};
use crate::i18n::{find, t};
use crate::prefs::Prefs;

/// Which face a box names.
type Slot = fn(&mut Prefs) -> &mut Option<String>;

/// The faces being typed, each saved on Enter or when its box loses focus.
pub struct Faces {
    ui: Entity<InputState>,
    code: Entity<InputState>,
    _saving: [Subscription; 2],
}

impl Faces {
    pub fn new(prefs: &Prefs, window: &mut Window, cx: &mut Context<Shell>) -> Self {
        let (ui, ui_saving) = face(
            prefs.ui_font.as_deref(),
            type_::UI_FONT,
            |prefs| &mut prefs.ui_font,
            window,
            cx,
        );
        let (code, code_saving) = face(
            prefs.code_font.as_deref(),
            type_::CODE_FONT,
            |prefs| &mut prefs.code_font,
            window,
            cx,
        );
        Self {
            ui,
            code,
            _saving: [ui_saving, code_saving],
        }
    }
}

fn face(
    current: Option<&str>,
    default: &'static str,
    slot: Slot,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> (Entity<InputState>, Subscription) {
    let input = cx.new(|cx| {
        let mut input = InputState::new(window, cx).placeholder(default);
        input.set_value(current.unwrap_or_default().to_string(), window, cx);
        input
    });
    let saving = cx.subscribe(&input, move |shell, input, event: &InputEvent, cx| {
        if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
            let face = input.read(cx).value().trim().to_string();
            shell
                .prefs
                .update(|prefs| *slot(prefs) = (!face.is_empty()).then_some(face));
            shell.restyle(cx);
        }
    });
    (input, saving)
}

/// A row whose control is a box the face's name is typed into.
pub fn face_row(
    id: &'static str,
    (title, description): (&'static str, &'static str),
    input: &Entity<InputState>,
) -> AnyElement {
    rows::row(id, t(title), t(description))
        .child(
            rows::field(div())
                .w(px(208.))
                .rounded(corner_px(7.))
                .text_size(text_px(12.5))
                .child(Input::new(input).appearance(false).small()),
        )
        .into_any_element()
}

impl Faces {
    pub fn code_row(&self) -> AnyElement {
        face_row(
            "code-font",
            (
                "settings.general.row.font.title",
                "settings.general.row.font.description",
            ),
            &self.code,
        )
    }
}

fn said(key: &str) -> SharedString {
    find(key).map_or_else(|| key.to_string().into(), Into::into)
}

pub fn render(
    shell: &Shell,
    (faces, colors): (&Faces, &Colors),
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let own = customised(shell).then(|| colors.palette(shell, cx));
    let mut personal = colors.backdrop(shell, cx);
    personal.push(corners(shell, cx));
    let face = face_row(
        "ui-font",
        (
            "settings.general.row.uiFont.title",
            "settings.general.row.uiFont.description",
        ),
        &faces.ui,
    );
    div()
        .flex()
        .flex_col()
        .gap(px(20.))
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
