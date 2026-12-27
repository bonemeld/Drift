//! About: what this is, which version, and its website.

use gpui_kit::{
    AnyElement, Context, FontWeight, IntoElement as _, ParentElement as _, StatefulInteractiveElement as _,
    Styled as _, Window, div,
};

use super::rows;
use crate::app::Shell;
use crate::design::{color, motion, px, text_px, type_};
use crate::i18n::t;
use crate::jellyfish::Jellyfish;
use crate::mascot::{Swim, mascot};

const WEBSITE: &str = "https://driftagent.dev";

pub fn render(shell: &Shell, window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    let top = div()
        .flex()
        .flex_col()
        .items_center()
        .gap(px(8.))
        .py(px(16.))
        .child(match motion::enabled() {
            true => window
                .use_keyed_state("about-jellyfish", cx, |window, cx| Jellyfish::new(window, cx))
                .into_any_element(),
            false => mascot(Swim::Still).into_any_element(),
        })
        .child(
            div()
                .text_size(text_px(16.))
                .font_weight(FontWeight::SEMIBOLD)
                .child("drift"),
        )
        .child(
            div()
                .text_size(text_px(12.))
                .text_color(color::ink_muted())
                .child(t("drift.about.description")),
        );
    let number = div()
        .font_family(type_::code_font())
        .text_size(text_px(12.))
        .text_color(color::ink_muted())
        .child(crate::host::VERSION);
    let site = rows::button("about-website", WEBSITE.trim_start_matches("https://"))
        .on_click(cx.listener(|_, _, _, cx| cx.open_url(WEBSITE)));
    let version = rows::row(
        "about-version",
        t("drift.about.row.app.title"),
        t("drift.about.row.app.description"),
    )
    .child(number);
    let (can, ability) = match shell.host.installed {
        true => ("drift.about.row.updates.installed", "drift.about.updates.available"),
        false => ("drift.about.row.updates.local", "drift.about.updates.unavailable"),
    };
    let updates = rows::row("about-updates", t("drift.about.row.updates.title"), t(can)).child(rows::badge(
        t(ability),
        color::ink_muted(),
        false,
    ));
    div()
        .flex()
        .flex_col()
        .gap(px(rows::APART))
        .child(top)
        .child(rows::group(
            t("drift.about.group.build"),
            std::iter::once(version.into_any_element()).chain(crate::host::UPDATES.then(|| updates.into_any_element())),
        ))
        .child(rows::group(
            t("drift.about.group.links"),
            [rows::row(
                "about-site",
                t("drift.about.row.website.title"),
                t("drift.about.row.website.description"),
            )
            .child(site)
            .into_any_element()],
        ))
        .into_any_element()
}
