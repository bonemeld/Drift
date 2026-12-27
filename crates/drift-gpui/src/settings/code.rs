//! Code: the face, size, tabs and wrapping code is set in, and how diffs mark what changed.

use std::rc::Rc;

use gpui_kit::{AnyElement, Context, IntoElement as _, ParentElement as _, SharedString, Styled as _, Window, div};

use crate::design::px;
use crate::design::syntax::Syntax;

use super::rows::{self, Change, Dropdown};
use crate::app::Shell;
use crate::diff;
use crate::i18n::{find, t, t_with};
use crate::prefs::{Code, Indicator};

/// A small edit shown as the transcript shows diffs, so every setting below can be seen as it changes.
const SAMPLE: &str =
    "@@ -1,3 +1,3 @@\n function greet(name: string) {\n-\treturn \"Hello, \" + name;\n+\treturn `Hello, ${name}!`;\n }";

const INDICATORS: [(&str, &str, Indicator); 3] = [
    ("symbols", "drift.code.diffIndicators.symbols", Indicator::Symbols),
    ("bars", "drift.code.diffIndicators.bars", Indicator::Bars),
    (
        "background",
        "drift.code.diffIndicators.background",
        Indicator::Background,
    ),
];

impl Shell {
    /// Changes how code is set, saves it, and shows it.
    fn change_code(&mut self, change: impl FnOnce(&mut Code), cx: &mut Context<Self>) {
        self.prefs.update(|prefs| change(&mut prefs.code));
        self.restyle(cx);
    }
}

fn copy(title: &'static str, description: &'static str) -> (SharedString, SharedString) {
    (t(title).into(), t(description).into())
}

fn flip(field: fn(&mut Code) -> &mut bool) -> Change {
    Rc::new(move |shell, cx| {
        shell.change_code(
            |code| {
                let on = field(code);
                *on = !*on;
            },
            cx,
        );
    })
}

pub fn render(shell: &Shell, window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    let code = shell.prefs.code;
    let palettes = Syntax::ALL
        .into_iter()
        .map(|(_, key)| {
            let label = find(&format!("drift.code.theme.{key}")).unwrap_or(key);
            (key.into(), label.into())
        })
        .collect();
    let chosen = Syntax::ALL.iter().find(|(syntax, _)| *syntax == code.syntax);
    let palette = rows::row(
        "syntax-theme",
        t("drift.code.syntaxTheme.title"),
        t("drift.code.syntaxTheme.description"),
    )
    .child(rows::dropdown(
        "syntax-theme-pick",
        Dropdown::one(palettes, chosen.map_or("automatic", |(_, key)| key)),
        Rc::new(|shell, key, cx| {
            if let Some((syntax, _)) = Syntax::ALL.iter().find(|(_, known)| *known == key) {
                shell.change_code(|code| code.syntax = *syntax, cx);
            }
        }),
        cx,
    ))
    .into_any_element();
    let face = super::appearance::face_row(shell, true, window, cx);
    let sample = div()
        .p(px(rows::EDGE))
        .child(diff::unified("code-sample", "greet.ts", SAMPLE, 320.))
        .into_any_element();
    div()
        .flex()
        .flex_col()
        .gap(px(rows::APART))
        .child(rows::group(t("drift.code.syntax"), [sample, palette, face]))
        .child(rows::group(t("drift.code.layout"), layout(&code, cx)))
        .child(rows::group(t("drift.code.diffs"), diffs(&code, cx)))
        .into_any_element()
}

fn layout(code: &Code, cx: &mut Context<Shell>) -> [AnyElement; 3] {
    let sizes = Code::SIZES
        .into_iter()
        .map(|size| (size.to_string().into(), size.to_string().into()))
        .collect();
    let size = rows::segmented(
        "code-size",
        sizes,
        &code.font_size.to_string(),
        Rc::new(|shell, key, cx| {
            if let Ok(size) = key.parse() {
                shell.change_code(|code| code.font_size = size, cx);
            }
        }),
        cx,
    );
    let widths = Code::TABS
        .into_iter()
        .map(|width| {
            let label = t_with("drift.code.spaces", &[("count", &width.to_string())]);
            (width.to_string().into(), SharedString::from(label))
        })
        .collect();
    let tabs = rows::segmented(
        "code-tabs",
        widths,
        &code.tab_width.to_string(),
        Rc::new(|shell, key, cx| {
            if let Ok(width) = key.parse() {
                shell.change_code(|code| code.tab_width = width, cx);
            }
        }),
        cx,
    );
    [
        rows::row(
            "code-size-row",
            t("drift.code.fontSize.title"),
            t("drift.code.fontSize.description"),
        )
        .child(size)
        .into_any_element(),
        rows::row(
            "code-tabs-row",
            t("drift.code.tabWidth.title"),
            t("drift.code.tabWidth.description"),
        )
        .child(tabs)
        .into_any_element(),
        rows::switch(
            "code-wrap",
            copy("drift.code.wordWrap.title", "drift.code.wordWrap.description"),
            Some(code.word_wrap),
            flip(|code| &mut code.word_wrap),
            cx,
        ),
    ]
}

fn diffs(code: &Code, cx: &mut Context<Shell>) -> [AnyElement; 3] {
    let selected = INDICATORS
        .iter()
        .find(|(.., indicator)| *indicator == code.diff_indicator)
        .map_or("background", |(key, ..)| key);
    let indicator = rows::segmented(
        "diff-indicator",
        INDICATORS
            .iter()
            .map(|(key, label, _)| ((*key).into(), t(label).into()))
            .collect(),
        selected,
        Rc::new(|shell, key, cx| {
            if let Some((.., indicator)) = INDICATORS.iter().find(|(known, ..)| *known == key) {
                shell.change_code(|code| code.diff_indicator = *indicator, cx);
            }
        }),
        cx,
    );
    [
        rows::switch(
            "diff-wrap",
            copy("drift.code.diffWordWrap.title", "drift.code.diffWordWrap.description"),
            Some(code.diff_word_wrap),
            flip(|code| &mut code.diff_word_wrap),
            cx,
        ),
        rows::switch(
            "diff-numbers",
            copy("drift.code.lineNumbers.title", "drift.code.lineNumbers.description"),
            Some(code.diff_line_numbers),
            flip(|code| &mut code.diff_line_numbers),
            cx,
        ),
        rows::row(
            "diff-indicator-row",
            t("drift.code.diffIndicator.title"),
            t("drift.code.diffIndicator.description"),
        )
        .child(indicator)
        .into_any_element(),
    ]
}
