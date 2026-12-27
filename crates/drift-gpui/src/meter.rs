//! The header's context meter: a ring with how full the open conversation's context is, and on hover the window,
//! what fills it, what is left before compaction, and what the conversation cost.

use std::time::Duration;

use gpui_kit::component::hover_card::HoverCard;
use gpui_kit::component::progress::ProgressCircle;
use gpui_kit::{
    Anchor, AnyElement, App, Context, FontWeight, Hsla, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, div, prelude::FluentBuilder as _, relative, svg,
};

use crate::app::Shell;
use crate::choice;
use crate::design::{Cut as _, color, corner_px, icon_px, motion, px, slim, text_px};
use crate::i18n::t;
use crate::modal::Modal;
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
pub fn compact(count: u64) -> String {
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
    let width = |tokens: u64| relative(tokens as f32 / window as f32);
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
                .map(|(share, tokens)| div().h_full().min_w(px(1.)).w(width(*tokens)).bg(share_look(*share).1)),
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

/// The plan's limits on the account the chat's next turn would use, named when the provider has several.
fn usage_section(shell: &Shell, session: &str, provider: &str, cx: &App) -> Option<AnyElement> {
    let entry = shell.usage.get(provider).cloned().unwrap_or_default();
    if entry.accounts.is_none() && !entry.loading {
        return None;
    }
    let pinned = shell.session(session).and_then(|session| session.account.as_deref());
    let transcript = shell.transcript.read(cx);
    let account = crate::usage::active_account(&entry, pinned, transcript.last_account(provider));
    let accounts = entry.accounts.as_deref().unwrap_or_default();
    let provider_name = shell
        .providers
        .iter()
        .find(|known| known.id == provider)
        .map_or_else(|| provider.to_string(), |known| known.name.clone());
    let named = account.filter(|_| accounts.len() > 1).map(|account| {
        let number = accounts.iter().position(|other| other.key == account.key).unwrap_or(0) + 1;
        account.label.clone().unwrap_or_else(|| {
            crate::i18n::t_with("drift.provider.accounts.unnamed", &[("number", &number.to_string())])
        })
    });
    let title = match account
        .and_then(|account| account.usage.as_ref())
        .and_then(|usage| usage.plan.as_deref())
    {
        Some(plan) => format!("{} \u{b7} {}", t("drift.usage.title"), crate::usage::plan_label(plan)),
        None => t("drift.usage.title").to_string(),
    };
    let head = div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(8.))
        .text_color(color::ink_muted())
        .child(div().flex_shrink_0().child(title))
        .child(
            div()
                .flex()
                .min_w_0()
                .items_center()
                .gap(px(6.))
                .text_color(color::ink_faint())
                .child(
                    svg()
                        .path(crate::assets::provider_mark(provider))
                        .size(icon_px(14.))
                        .flex_shrink_0()
                        .text_color(color::ink_faint()),
                )
                .child(div().truncate().cut(named.unwrap_or(provider_name))),
        );
    let body = crate::usage::account_limits("meter-usage", &entry, account);
    Some(
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .mt(px(10.))
            .pt(px(10.))
            .border_t_1()
            .border_color(color::edge())
            .child(head)
            .child(body)
            .into_any_element(),
    )
}

/// How full the open conversation's context is, for the chosen model when it has one.
fn fill_of(shell: &Shell, session: &str, cx: &App) -> Option<Fill> {
    let model = shell.choice(Some(session)).model;
    let chosen = model.as_ref().and_then(|model| choice::find(&shell.providers, model));
    shell
        .transcript
        .read(cx)
        .fill(|own| chosen.or_else(|| choice::find(&shell.providers, own)))
}

/// The meter's card: the window and what fills it, then the plan's limits; the debug dock shows it too.
pub fn details(shell: &Shell, session: &str, cx: &App) -> AnyElement {
    let provider = shell.choice(Some(session)).model.map(|model| model.provider);
    let body = match fill_of(shell, session, cx) {
        Some(fill) => card(&fill, shell.transcript.read(cx)),
        None => div()
            .text_color(color::ink_faint())
            .child(t("drift.context.pending"))
            .into_any_element(),
    };
    div()
        .text_size(text_px(if slim() { 14. } else { 12. }))
        .child(body)
        .children(provider.and_then(|provider| usage_section(shell, session, &provider, cx)))
        .into_any_element()
}

pub fn render(shell: &Shell, cx: &mut Context<Shell>) -> Option<AnyElement> {
    let session = shell.open_session(cx)?;
    let asked = shell.choice(Some(&session)).model.map(|model| model.provider);
    let entity = cx.entity();
    let percent = fill_of(shell, &session, cx).map(|fill| fill.percent);
    let trigger = div()
        .id("context-trigger")
        .on_hover(cx.listener(move |shell, hovered: &bool, _, cx| {
            if let (true, Some(provider)) = (*hovered, asked.as_deref()) {
                shell.refresh_usage(provider, false, cx);
            }
        }))
        .on_click({
            let session = session.clone();
            cx.listener(move |shell, _, window, cx| match slim() {
                true => shell.open_modal(Modal::Meter(session.clone()), None, window, cx),
                false => shell.toggle_debug(cx),
            })
        })
        .flex()
        .flex_shrink_0()
        .items_center()
        .gap(px(6.))
        .h(px(24.))
        .ml(px(8.))
        .px(px(4.))
        .rounded(corner_px(6.))
        .when(slim(), |meter| meter.size(px(44.)).ml_0().px_0().justify_center())
        .cursor_pointer()
        .hover(|meter| meter.bg(color::hover()))
        .text_size(text_px(11.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(match percent.unwrap_or(0) {
            70.. => tone(percent.unwrap_or(0)),
            _ => color::ink_faint(),
        })
        .child(
            ProgressCircle::new("context-ring")
                .value(percent.unwrap_or(0) as f32)
                .color(tone(percent.unwrap_or(0)))
                .size(px(if slim() { 20. } else { 16. })),
        )
        .when(!slim(), |meter| {
            meter.child(percent.map_or("--".into(), |percent| format!("{percent}%")))
        });
    if slim() {
        return Some(trigger.into_any_element());
    }
    let card = HoverCard::new("context-meter")
        .anchor(Anchor::TopRight)
        .appearance(false)
        .open_delay(Duration::ZERO)
        .close_delay(Duration::ZERO)
        .trigger(trigger)
        .content(move |_, _, cx| {
            let card = div()
                .w(px(WIDTH))
                .rounded(corner_px(8.))
                .border_1()
                .border_color(color::edge())
                .bg(color::overlay())
                .shadow_lg()
                .px(px(12.))
                .py(px(10.))
                .child(details(entity.read(cx), &session, cx));
            // The gap is part of the card, so crossing it does not close it.
            div()
                .pt(px(6.))
                .child(motion::rise_in(card, "context-card", motion::POP))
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
