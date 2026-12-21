//! The header's context meter: a ring with how full the open conversation's context is, and on hover the window,
//! what fills it, what is left before compaction, and what the conversation cost.

use std::time::Duration;

use gpui_kit::component::hover_card::HoverCard;
use gpui_kit::component::progress::ProgressCircle;
use gpui_kit::{
    Anchor, AnyElement, Context, Entity, FontWeight, Hsla, InteractiveElement as _, IntoElement, ParentElement as _,
    Styled as _, div, px,
};

use crate::app::Shell;
use crate::choice;
use crate::design::color;
use crate::i18n::t;
use crate::transcript::Transcript;
use crate::transcript::context::{Fill, Share};

const WIDTH: f32 = 320.;

fn tone(percent: u64) -> Hsla {
    if percent >= 90 {
        color::danger()
    } else if percent >= 70 {
        color::warn()
    } else {
        color::accent()
    }
}

/// 950, 12.3K, 1.2M.
fn compact(count: u64) -> String {
    if count < 1_000 {
        return count.to_string();
    }
    let (value, unit) = match count < 1_000_000 {
        true => (count as f64 / 1e3, "K"),
        false => (count as f64 / 1e6, "M"),
    };
    let shown = format!("{value:.1}");
    format!("{}{unit}", shown.trim_end_matches(".0"))
}

fn share_look(share: Share) -> (&'static str, Hsla) {
    match share {
        Share::System => ("drift.context.systemAndTools", color::accent()),
        Share::User => ("drift.context.user", color::ok()),
        Share::Assistant => ("drift.context.assistant", color::ink_muted()),
        Share::Tool => ("drift.context.tool", color::warn()),
    }
}

fn line(label: &str, value: String) -> impl IntoElement {
    div()
        .flex()
        .justify_between()
        .gap(px(16.))
        .text_color(color::ink_muted())
        .child(div().flex_shrink_0().child(label.to_string()))
        .child(div().text_color(color::ink()).child(value))
}

/// The window's bar, split by what fills it, and one line per share.
fn breakdown(shares: &[(Share, u64)], window: u64) -> impl IntoElement {
    let width = |tokens: u64| px((tokens as f32 / window as f32 * (WIDTH - 24.)).max(1.));
    let bar = div()
        .flex()
        .h(px(6.))
        .w_full()
        .rounded_full()
        .overflow_hidden()
        .bg(color::edge_strong())
        .children(
            shares
                .iter()
                .map(|(share, tokens)| div().h_full().w(width(*tokens)).bg(share_look(*share).1)),
        );
    let rows = shares.iter().map(|(share, tokens)| {
        let (label, dot) = share_look(*share);
        let percent = tokens * 100 / window;
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .text_color(color::ink_muted())
            .child(div().size(px(6.)).rounded_full().bg(dot))
            .child(div().flex_1().child(t(label)))
            .child(
                div()
                    .text_color(color::ink_faint())
                    .child(format!("{} \u{b7} {percent}%", compact(*tokens))),
            )
    });
    div().flex().flex_col().gap(px(6.)).child(bar).children(rows)
}

fn card(fill: &Fill, transcript: &Transcript) -> AnyElement {
    let window = format!("{} / {} ({}%)", compact(fill.count), compact(fill.window), fill.percent);
    let cost = (fill.cost > 0.).then(|| line(t("context.usage.cost"), format!("${:.2}", fill.cost)));
    let miss = fill.cache_miss.as_ref().map(|why| {
        div()
            .flex()
            .justify_between()
            .gap(px(16.))
            .text_color(color::ink_muted())
            .child(div().flex_shrink_0().child(t("drift.context.cacheMiss")))
            .child(div().text_color(color::ink_faint()).child(why.clone()))
    });
    div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .child(line(t("drift.context.window"), window))
        .child(breakdown(&transcript.shares(fill.count), fill.window))
        .child(line(t("drift.context.untilCompaction"), compact(fill.until_compaction)))
        .children(cost)
        .children(miss)
        .into_any_element()
}

pub fn render(shell: &Shell, cx: &mut Context<Shell>) -> Option<AnyElement> {
    let session = shell.open_session(cx)?;
    let chosen = shell.choice(Some(&session)).model;
    let chosen = chosen.as_ref().and_then(|model| choice::find(&shell.providers, model));
    let fill = shell
        .transcript
        .read(cx)
        .fill(|own| chosen.or_else(|| choice::find(&shell.providers, own)));
    let percent = fill.as_ref().map_or(0, |fill| fill.percent);
    let trigger = div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .gap(px(6.))
        .h(px(24.))
        .ml(px(8.))
        .px(px(4.))
        .rounded(px(6.))
        .hover(|meter| meter.bg(color::raised()))
        .text_size(px(10.9))
        .font_weight(FontWeight::MEDIUM)
        .text_color(match percent {
            70.. => tone(percent),
            _ => color::ink_faint(),
        })
        .child(
            ProgressCircle::new("context-ring")
                .value(percent as f32)
                .color(tone(percent))
                .size(px(16.)),
        )
        .child(fill.as_ref().map_or("--".into(), |fill| format!("{}%", fill.percent)));
    let transcript: Entity<Transcript> = shell.transcript.clone();
    let card = HoverCard::new("context-meter")
        .anchor(Anchor::TopRight)
        .appearance(false)
        .open_delay(Duration::from_millis(150))
        .trigger(trigger)
        .content(move |_, _, cx| {
            let body = match &fill {
                Some(fill) => card(fill, transcript.read(cx)),
                None => div()
                    .text_color(color::ink_faint())
                    .child(t("drift.context.pending"))
                    .into_any_element(),
            };
            div()
                .mt(px(6.))
                .w(px(WIDTH))
                .rounded(px(8.))
                .border_1()
                .border_color(color::edge())
                .bg(color::overlay())
                .shadow_lg()
                .px(px(12.))
                .py(px(10.))
                .text_size(px(12.))
                .child(body)
        });
    Some(card.into_any_element())
}

#[cfg(test)]
mod tests {
    use super::compact;

    #[test]
    fn counts_read_short() {
        assert_eq!(compact(950), "950");
        assert_eq!(compact(12_340), "12.3K");
        assert_eq!(compact(200_000), "200K");
        assert_eq!(compact(1_250_000), "1.2M");
    }
}
