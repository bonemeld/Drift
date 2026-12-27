//! Storage: what Drift keeps on this disk by kind, how many threads, and buttons that take some of it back.

use std::future::Future;

use drift_types::storage::Storage;
use gpui_kit::{
    AnyElement, Context, FontWeight, Hsla, IntoElement as _, ParentElement as _, StatefulInteractiveElement as _,
    Styled as _, div, relative,
};

use super::{Settings, panel, rows};
use crate::app::Shell;
use crate::design::{Cut as _, color, control, px, text_px};
use crate::engine::Error;
use crate::i18n::{t, t_with};

#[derive(Clone, Copy, PartialEq)]
enum Doing {
    Reading,
    Cleaning,
    Compacting,
}

#[derive(Default)]
pub struct Kept {
    now: Option<Storage>,
    doing: Option<Doing>,
}

impl Shell {
    pub fn read_storage(&mut self, cx: &mut Context<Self>) {
        let client = self.client.clone();
        self.act_on_storage(Doing::Reading, async move { client.storage().await }, cx);
    }

    fn act_on_storage(
        &mut self,
        doing: Doing,
        act: impl Future<Output = Result<Storage, Error>> + 'static,
        cx: &mut Context<Self>,
    ) {
        let Some(settings) = self.settings() else { return };
        if settings.storage.doing.is_some() {
            return;
        }
        settings.storage.doing = Some(doing);
        self.ask(
            async move { Ok(act.await) },
            move |settings, kept| {
                settings.storage.doing = None;
                let kept = match kept {
                    Ok(kept) => kept,
                    Err(error) => return settings.error = Some(error.to_string()),
                };
                let freed = settings
                    .storage
                    .now
                    .as_ref()
                    .map_or(0, |before| before.total - kept.total);
                settings.notice = (doing != Doing::Reading).then(|| match freed > 0 {
                    true => t_with("drift.storage.freed", &[("size", &sized(freed))]),
                    false => t("drift.storage.freedNothing").into(),
                });
                settings.storage.now = Some(kept);
            },
            cx,
        );
    }
}

/// 950 B, 12.3 MB, 120 GB.
fn sized(bytes: i64) -> String {
    let mut value = bytes.max(0) as f64;
    let mut units = ["B", "KB", "MB", "GB", "TB"].into_iter();
    let mut unit = units.next().unwrap_or_default();
    for next in units {
        if value < 1024. {
            break;
        }
        value /= 1024.;
        unit = next;
    }
    match unit == "B" || value >= 100. {
        true => format!("{value:.0} {unit}"),
        false => format!("{value:.1} {unit}"),
    }
}

/// What is kept: its name, what it is for, its bytes and its colour in the bar.
type Band = (&'static str, &'static str, i64, Hsla);

fn bands(kept: &Storage) -> Vec<Band> {
    let bands = [
        (
            t("drift.storage.table.part"),
            t("drift.storage.table.part.hint"),
            kept.messages,
            color::ok(),
        ),
        (
            t("drift.storage.table.blob"),
            t("drift.storage.table.blob.hint"),
            kept.images,
            color::warn(),
        ),
        (
            t("drift.storage.table.undo"),
            t("drift.storage.table.undo.hint"),
            kept.undo,
            color::accent(),
        ),
        (
            t("drift.storage.table.output"),
            t("drift.storage.table.output.hint"),
            kept.output,
            color::ink_faint(),
        ),
        (t("drift.storage.free"), "", kept.free, color::edge_strong()),
    ];
    bands.into_iter().filter(|(_, _, bytes, _)| *bytes > 0).collect()
}

pub fn render(settings: &Settings, cx: &mut Context<Shell>) -> AnyElement {
    let doing = settings.storage.doing;
    let page = div().flex().flex_col().gap(px(rows::APART));
    let Some(kept) = &settings.storage.now else {
        return page
            .children(doing.map(|_| panel::plain(t("common.loading"))))
            .into_any_element();
    };
    page.child(usage(kept, doing.is_some(), cx))
        .child(threads(kept))
        .child(manage(doing, cx))
        .into_any_element()
}

fn usage(kept: &Storage, busy: bool, cx: &mut Context<Shell>) -> AnyElement {
    let refresh = rows::button("storage-refresh", t("drift.storage.refresh"));
    let refresh = match busy {
        true => control::disabled(refresh),
        false => refresh.on_click(cx.listener(|shell, _, _, cx| shell.read_storage(cx))),
    };
    let total = div()
        .flex()
        .items_center()
        .justify_between()
        .child(
            div()
                .text_size(text_px(24.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(sized(kept.total)),
        )
        .child(refresh);
    let bands = bands(kept);
    // Bytes no band has, such as indexes, leave the end of the bar empty.
    let whole = kept.total.max(1) as f32;
    let bar = bands.iter().map(|(_, _, bytes, ink)| {
        div()
            .h_full()
            .flex_shrink_0()
            .w(relative(*bytes as f32 / whole))
            .bg(*ink)
    });
    let bar = div()
        .flex()
        .h(px(12.))
        .overflow_hidden()
        .rounded_full()
        .bg(color::raised())
        .children(bar);
    let legend = bands.iter().map(|(name, hint, bytes, ink)| {
        div()
            .flex()
            .items_center()
            .gap(px(10.))
            .text_size(text_px(13.))
            .child(div().size(px(10.)).flex_shrink_0().rounded_full().bg(*ink))
            .child(div().flex_1().min_w_0().truncate().cut(*name))
            .child(
                div()
                    .text_size(text_px(12.))
                    .text_color(color::ink_faint())
                    .child(*hint),
            )
            .child(div().text_color(color::ink_muted()).child(sized(*bytes)))
    });
    let small = |text: String| {
        div()
            .text_size(text_px(12.))
            .text_color(color::ink_faint())
            .truncate()
            .cut(text)
    };
    let body = div()
        .flex()
        .flex_col()
        .gap(px(12.))
        .p(px(rows::EDGE))
        .child(total)
        .child(bar)
        .child(div().flex().flex_col().gap(px(6.)).children(legend))
        .child(small(t("drift.storage.estimated").into()))
        .child(small(kept.path.clone()));
    rows::card([body.into_any_element()]).into_any_element()
}

fn threads(kept: &Storage) -> AnyElement {
    let counts = [
        (
            "drift.storage.sessions.total",
            "drift.storage.sessions.total.description",
            kept.threads,
        ),
        (
            "drift.storage.sessions.subagent",
            "drift.storage.sessions.subagent.description",
            kept.subagent_threads,
        ),
        (
            "drift.storage.sessions.archived",
            "drift.storage.sessions.archived.description",
            kept.archived_threads,
        ),
    ];
    let counts = counts.map(|(title, about, count)| {
        let count = div()
            .text_size(text_px(13.))
            .text_color(color::ink_muted())
            .child(count.to_string());
        rows::row(title, t(title), t(about)).child(count).into_any_element()
    });
    rows::group(t("drift.storage.sessions"), counts)
}

fn manage(doing: Option<Doing>, cx: &mut Context<Shell>) -> AnyElement {
    let clean = match doing == Some(Doing::Cleaning) {
        true => t("drift.storage.pruning"),
        false => t("drift.storage.prune.action"),
    };
    let compact = match doing == Some(Doing::Compacting) {
        true => t("drift.storage.compacting"),
        false => t("drift.storage.compact.action"),
    };
    let clean = rows::button("storage-clean", clean);
    let compact = rows::button("storage-compact", compact);
    let [clean, compact] = match doing {
        Some(_) => [control::disabled(clean), control::disabled(compact)],
        None => [
            clean.on_click(cx.listener(|shell, _, _, cx| {
                let client = shell.client.clone();
                shell.act_on_storage(Doing::Cleaning, async move { client.clean_storage().await }, cx);
            })),
            compact.on_click(cx.listener(|shell, _, _, cx| {
                let client = shell.client.clone();
                shell.act_on_storage(Doing::Compacting, async move { client.compact_storage().await }, cx);
            })),
        ],
    };
    let row = |title: &'static str, about: &'static str, button| {
        rows::row(title, t(title), t(about)).child(button).into_any_element()
    };
    rows::group(
        t("drift.storage.actions"),
        [
            row("drift.storage.prune", "drift.storage.prune.description", clean),
            row("drift.storage.compact", "drift.storage.compact.description", compact),
        ],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_read_short() {
        let shown = [0, 950, 12_900_000, 128_849_018_880].map(sized);
        assert_eq!(shown, ["0 B", "950 B", "12.3 MB", "120 GB"]);
    }
}
