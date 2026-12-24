//! The colours and the picture of the user's own: the accent, the custom base's three colours, and what lies behind
//! the conversation.

use gpui_kit::component::color_picker::{ColorPicker, ColorPickerEvent, ColorPickerState};
use gpui_kit::component::slider::{Slider, SliderEvent, SliderState};
use gpui_kit::component::{Icon, Sizable as _};
use gpui_kit::{
    AnyElement, AppContext as _, Context, Entity, Hsla, IntoElement as _, ParentElement as _, Rgba, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, Window, div, prelude::FluentBuilder as _, rgb,
};

use super::rows;
use crate::app::Shell;
use crate::backdrop::{BLUR, STRENGTH};
use crate::design::color::{self, BASES, CUSTOM, Custom};
use crate::design::{px, text_px, type_};
use crate::i18n::{find, t};
use crate::prefs::Prefs;

/// Which of the custom base's colours a box holds.
type Slot = fn(&mut Custom) -> &mut String;

/// The custom base's colours in the order they show; its accent is the accent row's.
const SLOTS: [(&str, Slot); 3] = [
    ("drift.color.background", |custom| &mut custom.background),
    ("drift.color.surface", |custom| &mut custom.surface),
    ("drift.color.text", |custom| &mut custom.text),
];

pub struct Colors {
    accent: Entity<ColorPickerState>,
    own: [Entity<ColorPickerState>; 3],
    strength: Entity<SliderState>,
    blur: Entity<SliderState>,
    /// A base's colours were copied into the custom one.
    copied: bool,
    _saving: Vec<Subscription>,
}

fn written(color: Hsla) -> String {
    let Rgba { r, g, b, .. } = color.into();
    let [r, g, b] = [r, g, b].map(|channel| (channel * 255.).round() as u8);
    format!("#{r:02x}{g:02x}{b:02x}")
}

fn shade(hex: u32) -> Hsla {
    rgb(hex).into()
}

impl Colors {
    pub fn new(prefs: &Prefs, window: &mut Window, cx: &mut Context<Shell>) -> Self {
        let mut saving = Vec::new();
        let mut picker = |now: Option<&str>, save: fn(&mut Prefs, usize, String), nth: usize| {
            let now = now.and_then(color::hex).map(shade);
            let state = cx.new(|cx| {
                let state = ColorPickerState::new(window, cx);
                match now {
                    Some(now) => state.default_value(now),
                    None => state,
                }
            });
            saving.push(cx.subscribe(&state, move |shell, _, event: &ColorPickerEvent, cx| {
                if let ColorPickerEvent::Change(Some(chosen)) = event {
                    shell.prefs.update(|prefs| save(prefs, nth, written(*chosen)));
                    shell.restyle(cx);
                }
            }));
            state
        };
        let accent = picker(
            prefs.accent.as_deref(),
            |prefs, _, chosen| prefs.accent = Some(chosen),
            0,
        );
        let own = [0, 1, 2].map(|nth| {
            let mut custom = prefs.custom_theme.clone();
            picker(
                Some(SLOTS[nth].1(&mut custom)),
                |prefs, nth, chosen| *SLOTS[nth].1(&mut prefs.custom_theme) = chosen,
                nth,
            )
        });
        let slider = |(least, most): (f32, f32), step: f32, now: f32, cx: &mut Context<Shell>| {
            cx.new(|_| SliderState::new().min(least).max(most).step(step).default_value(now))
        };
        let strength = slider(STRENGTH, 0.05, 1. - prefs.backdrop.dim, cx);
        let blur = slider(BLUR, 1., prefs.backdrop.blur, cx);
        saving.push(cx.subscribe(&strength, |shell, _, event: &SliderEvent, cx| {
            if let SliderEvent::Change(strength) = event {
                let dim = 1. - strength.start();
                shell.change_backdrop(|backdrop| backdrop.dim = dim, cx);
            }
        }));
        saving.push(cx.subscribe(&blur, |shell, _, event: &SliderEvent, cx| {
            if let SliderEvent::Change(blur) = event {
                let blur = blur.start();
                shell.change_backdrop(|backdrop| backdrop.blur = blur, cx);
            }
        }));
        Self {
            accent,
            own,
            strength,
            blur,
            copied: false,
            _saving: saving,
        }
    }

    /// The accent of the user's own, after the named ones.
    pub fn accent(&self, own: bool) -> AnyElement {
        let picker = ColorPicker::new(&self.accent).small();
        let picker = match own {
            true => picker,
            false => picker.icon(Icon::empty().path("icons/palette.svg")),
        };
        picker.accessibility_label(t("drift.accent.custom")).into_any_element()
    }

    /// The custom base's colours, and a base to copy them from.
    pub fn palette(&self, shell: &Shell, cx: &mut Context<Shell>) -> AnyElement {
        let mut custom = shell.prefs.custom_theme.clone();
        let boxes = SLOTS.iter().zip(&self.own).map(|((label, slot), state)| {
            let written = div()
                .font_family(type_::code_font())
                .text_size(text_px(11.))
                .text_color(color::ink_faint())
                .child(slot(&mut custom).to_uppercase());
            rows::field(div())
                .flex()
                .flex_1()
                .items_center()
                .gap(px(10.))
                .rounded(px(8.))
                .p(px(8.))
                .child(ColorPicker::new(state).small().accessibility_label(t(label)))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .child(div().text_size(text_px(12.)).child(t(label)))
                        .child(written),
                )
        });
        let from = match self.copied {
            true => "drift.settings.customPalette.copied",
            false => "drift.settings.customPalette.startFrom",
        };
        let starts = BASES.iter().map(|base| {
            let name = base.id.trim_start_matches("drift-");
            let label = find(&format!("drift.theme.{name}")).unwrap_or(name);
            let tokens = base.tokens;
            rows::button(format!("from-{name}"), SharedString::from(label)).on_click(cx.listener(
                move |shell, _, window, cx| {
                    shell.start_from([tokens.bg, tokens.surface, tokens.ink], window, cx);
                },
            ))
        });
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .p(px(rows::EDGE))
            .child(div().flex().gap(px(8.)).children(boxes))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(6.))
                    .text_size(text_px(12.))
                    .text_color(color::ink_muted())
                    .child(t(from))
                    .children(starts),
            )
            .into_any_element()
    }

    /// The picture behind the conversation, and while there is one, how much of it shows and how sharp.
    pub fn backdrop(&self, shell: &Shell, cx: &mut Context<Shell>) -> Vec<AnyElement> {
        let on = shell.prefs.backdrop.on;
        let choose = match on {
            true => "drift.backdrop.change",
            false => "drift.backdrop.choose",
        };
        let buttons =
            div()
                .flex()
                .flex_shrink_0()
                .gap(px(8.))
                .child(
                    rows::button("backdrop-choose", t(choose))
                        .on_click(cx.listener(|shell, _, _, cx| shell.choose_backdrop(cx))),
                )
                .when(on, |buttons| {
                    buttons.child(rows::button("backdrop-remove", t("drift.backdrop.remove")).on_click(
                        cx.listener(|shell, _, _, cx| shell.change_backdrop(|backdrop| backdrop.on = false, cx)),
                    ))
                });
        let mut shown = vec![
            rows::row("backdrop", t("drift.backdrop.title"), t("drift.backdrop.description"))
                .child(buttons)
                .into_any_element(),
        ];
        if !on {
            return shown;
        }
        for (id, title, description, state) in [
            (
                "backdrop-strength",
                "drift.backdrop.dim",
                "drift.backdrop.dim.description",
                &self.strength,
            ),
            (
                "backdrop-blur",
                "drift.backdrop.blur",
                "drift.backdrop.blur.description",
                &self.blur,
            ),
        ] {
            let slider = div()
                .w(px(180.))
                .flex_shrink_0()
                .child(Slider::new(state).accessibility_label(t(title)));
            shown.push(rows::row(id, t(title), t(description)).child(slider).into_any_element());
        }
        shown
    }
}

impl Shell {
    /// Gives the custom base another's colours, to adjust from there.
    fn start_from(&mut self, colors: [u32; 3], window: &mut Window, cx: &mut Context<Self>) {
        self.prefs.update(|prefs| {
            for ((_, slot), color) in SLOTS.iter().zip(colors) {
                *slot(&mut prefs.custom_theme) = format!("#{color:06x}");
            }
        });
        if let Some(settings) = self.settings() {
            settings.colors.copied = true;
            for (state, color) in settings.colors.own.clone().iter().zip(colors) {
                state.update(cx, |state, cx| state.set_value(shade(color), window, cx));
            }
        }
        self.restyle(cx);
    }
}

/// The custom base is the one in use.
pub fn customised(shell: &Shell) -> bool {
    shell.theme == CUSTOM
}
