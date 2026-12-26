//! Appearance's rows for the thinking indicator and for the cards over the composer.

use std::rc::Rc;

use gpui_kit::{
    AnyElement, Context, IntoElement as _, ParentElement as _, SharedString, StatefulInteractiveElement as _,
    Styled as _, Window, prelude::FluentBuilder as _,
};

use super::fields::{self, Look as Field};
use super::rows::{self, Dropdown};
use crate::app::Shell;
use crate::design::control;
use crate::i18n::{find, t};
use crate::prefs::{Cards, Figure, Look, Pace, Thinking, Tint};

/// How long the user's own text may be.
const LONGEST: usize = 40;

const FIGURES: [(&str, Figure); 4] = [
    ("orbs", Figure::Orbs),
    ("float", Figure::Float),
    ("dots", Figure::Dots),
    ("pulse", Figure::Pulse),
];
const TINTS: [(&str, Tint); 3] = [
    ("neutral", Tint::Neutral),
    ("accent", Tint::Accent),
    ("spectrum", Tint::Spectrum),
];
const PACES: [(&str, Pace); 3] = [("slow", Pace::Slow), ("normal", Pace::Normal), ("fast", Pace::Fast)];

/// The options of `choice` with their labels, and the key of the one that is `now`.
fn choices<T: Copy + PartialEq>(
    choice: &str,
    options: &[(&'static str, T)],
    now: T,
) -> (Vec<(SharedString, SharedString)>, &'static str) {
    let label = |key: &str| find(&format!("drift.settings.thinking.{choice}.{key}")).unwrap_or_default();
    let labels = options.iter().map(|(key, _)| ((*key).into(), label(key).into()));
    let chosen = options.iter().find(|(_, option)| *option == now);
    (labels.collect(), chosen.map_or("", |(key, _)| key))
}

/// Sets the option `key` names.
fn pick<T: Copy + 'static>(options: &'static [(&'static str, T)], set: fn(&mut Thinking, T)) -> rows::Pick {
    Rc::new(move |shell, key, cx| {
        if let Some((_, option)) = options.iter().find(|(known, _)| *known == key) {
            shell.change_look(|look| set(&mut look.thinking, *option), cx);
        }
    })
}

pub fn render(look: &Look, window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    let now = &look.thinking;
    let (figures, figure) = choices("style", &FIGURES, now.figure);
    let (tints, tint) = choices("tint", &TINTS, now.tint);
    let (paces, pace) = choices("speed", &PACES, now.speed);
    let row = |id: &'static str, title: &'static str, about: &'static str, control: AnyElement| {
        rows::row(id, t(title), t(about)).child(control).into_any_element()
    };
    let lines = [
        row(
            "thinking-preview",
            "drift.settings.thinking.preview.title",
            "drift.settings.thinking.preview.description",
            crate::thinking::indicator("thinking-shown", now),
        ),
        row(
            "thinking-style",
            "drift.settings.thinking.style.title",
            "drift.settings.thinking.style.description",
            rows::dropdown(
                "thinking-style-picker",
                Dropdown {
                    picture: Some(samples(now)),
                    ..Dropdown::one(figures, figure)
                },
                pick(&FIGURES, |thinking, figure| thinking.figure = figure),
                cx,
            ),
        ),
        row(
            "thinking-tint",
            "drift.settings.thinking.tint.title",
            "drift.settings.thinking.tint.description",
            rows::segmented(
                "thinking-tints",
                tints,
                tint,
                pick(&TINTS, |thinking, tint| thinking.tint = tint),
                cx,
            ),
        ),
        row(
            "thinking-speed",
            "drift.settings.thinking.speed.title",
            "drift.settings.thinking.speed.description",
            rows::segmented(
                "thinking-speeds",
                paces,
                pace,
                pick(&PACES, |thinking, speed| thinking.speed = speed),
                cx,
            ),
        ),
        label(now, window, cx),
        rows::switch(
            "thinking-shimmer",
            (
                t("drift.settings.thinking.shimmer.title").into(),
                t("drift.settings.thinking.shimmer.description").into(),
            ),
            now.label.then_some(now.shimmer),
            Rc::new(|shell, cx| shell.change_look(|look| look.thinking.shimmer = !look.thinking.shimmer, cx)),
            cx,
        ),
        rows::switch(
            "thinking-waiting",
            (
                t("drift.settings.waiting.title").into(),
                t("drift.settings.waiting.description").into(),
            ),
            Some(look.waiting),
            Rc::new(|shell, cx| shell.change_look(|look| look.waiting = !look.waiting, cx)),
            cx,
        ),
    ];
    rows::group(t("drift.settings.thinking"), lines)
}

/// Each figure moving beside its name.
fn samples(now: &Thinking) -> rows::Picture {
    let now = now.clone();
    Rc::new(move |key, place| {
        let figure = FIGURES.iter().find(|(known, _)| *known == key);
        let figure = figure.map_or(now.figure, |(_, figure)| *figure);
        crate::thinking::sample(format!("figure-{place}-{key}"), figure, &now)
    })
}

/// Whether text follows the figure, and the user's own.
fn label(now: &Thinking, window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    let own = now.label.then(|| {
        fields::saved(
            "thinking-text",
            (
                now.text.as_str(),
                Field {
                    width: Some(208.),
                    placeholder: t("drift.chat.thinking").into(),
                    live: true,
                    ..Field::default()
                },
            ),
            Rc::new(|shell, text, cx| {
                let text = text.chars().take(LONGEST).collect();
                shell.change_look(|look| look.thinking.text = text, cx);
            }),
            window,
            cx,
        )
    });
    let toggle = control::toggle("thinking-label-switch", now.label).on_click(cx.listener(|shell, _, _, cx| {
        shell.change_look(|look| look.thinking.label = !look.thinking.label, cx);
    }));
    rows::row(
        "thinking-label",
        t("drift.settings.thinking.label.title"),
        t("drift.settings.thinking.label.description"),
    )
    .when_some(own, |row, own| row.child(own))
    .child(toggle.cursor_pointer())
    .into_any_element()
}

type Card = fn(&mut Cards) -> &mut bool;

/// The cards over the composer that may be hidden; a request or a question always shows, as a turn waits on it.
pub fn cards(shown: &Cards, cx: &mut Context<Shell>) -> AnyElement {
    let cards: [(&str, Card); 3] = [
        ("todos", |cards| &mut cards.todos),
        ("tasks", |cards| &mut cards.tasks),
        ("revert", |cards| &mut cards.revert),
    ];
    let said = |key: String| SharedString::from(find(&key).unwrap_or_default());
    let styles = ["tucked", "separate"].map(|style| {
        let label = said(format!("drift.settings.composerCards.style.{style}"));
        (style.into(), label)
    });
    let style = rows::row(
        "card-style",
        t("drift.settings.composerCards.style.title"),
        t("drift.settings.composerCards.style.description"),
    )
    .child(rows::segmented(
        "card-style-pick",
        styles.to_vec(),
        if shown.separate { "separate" } else { "tucked" },
        Rc::new(|shell, key, cx| {
            shell.prefs.update(|prefs| prefs.cards.separate = key == "separate");
            cx.notify();
        }),
        cx,
    ))
    .into_any_element();
    let lines = cards.map(|(name, card)| {
        let title = format!("drift.settings.composerCards.{name}");
        rows::switch(
            &format!("card-{name}"),
            (said(format!("{title}.title")), said(format!("{title}.description"))),
            Some(*card(&mut shown.clone())),
            Rc::new(move |shell, cx| {
                shell.prefs.update(|prefs| {
                    let shown = card(&mut prefs.cards);
                    *shown = !*shown;
                });
                cx.notify();
            }),
            cx,
        )
    });
    rows::group(t("drift.settings.composerCards"), std::iter::once(style).chain(lines))
}
