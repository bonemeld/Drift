//! The card of a call that asks leave: what it would do, and the answers it can have.

use drift_types::permission::{Reason, Reply, Request};
use gpui_kit::component::input::Input;
use gpui_kit::{
    AnyElement, Context, Div, FontWeight, Hsla, InteractiveElement as _, IntoElement as _, ParentElement as _,
    SharedString, Stateful, StatefulInteractiveElement as _, Styled as _, Svg, div, prelude::FluentBuilder as _, svg,
};

use super::{grant_parts, row};
use crate::app::Shell;
use crate::design::control::{self, Tone};
use crate::design::{color, corner_px, icon_px, motion, px, text_px, type_};
use crate::diff;
use crate::dock::{TUCK, stacked};
use crate::i18n::{t, t_with};
use crate::wheel;

fn grant_label(grant: &drift_types::permission::Grant) -> String {
    let (kind, what) = grant_parts(grant);
    format!("{kind}: {what}")
}

/// Why the engine asks about a shell line no rule decided.
fn reason(reason: Reason) -> &'static str {
    t(match reason {
        Reason::Outside => "drift.permission.reason.outside",
        Reason::Unresolved => "drift.permission.reason.unresolved",
        Reason::Secret => "drift.permission.reason.secret",
        Reason::Searches => "drift.permission.reason.searches",
        Reason::BeyondUndo => "drift.permission.reason.beyondUndo",
        Reason::Moves => "drift.permission.reason.moves",
        Reason::Hidden => "drift.permission.reason.hidden",
    })
}

pub fn card(shell: &Shell, request: &Request, thread: Option<AnyElement>, cx: &mut Context<Shell>) -> AnyElement {
    let ask = &request.ask;
    let separate = shell.prefs.cards.separate;
    let change = ask
        .diff
        .as_deref()
        .filter(|change| !change.is_empty())
        .map(|change| div().mt(px(8.)).child(diff::unified("permit-diff", "", change, 320.)));
    let card = div()
        .w_full()
        .max_w(px(crate::transcript::COLUMN))
        .rounded(corner_px(12.))
        .border_1()
        .border_color(color::warn().opacity(0.4))
        .bg(color::surface())
        .shadow_lg()
        .pt(px(10.))
        .map(|card| stacked(card, separate).pb(px(if separate { 6. } else { 6. + TUCK })))
        .child(asked(request, thread).children(change))
        .child(answers(shell, request, cx));

    motion::rise_in(
        card,
        SharedString::from(format!("permit-{}", request.id)),
        motion::ENTER,
    )
    .into_any_element()
}

/// What the call would do, and why it asks.
fn asked(request: &Request, thread: Option<AnyElement>) -> Div {
    let ask = &request.ask;
    // A call with no description of its own is titled with its target; that is shown once, below.
    let title = (ask.title != ask.pattern).then(|| ask.title.clone());
    let header = div()
        .flex()
        .items_start()
        .justify_between()
        .gap(px(12.))
        .child(
            div()
                .flex()
                .flex_wrap()
                .min_w_0()
                .gap(px(6.))
                .text_size(text_px(14.))
                .font_weight(FontWeight::MEDIUM)
                .child(
                    div()
                        .text_color(color::warn())
                        .child(t("notification.permission.title")),
                )
                .children(title.map(|title| div().min_w_0().text_color(color::ink()).child(title))),
        )
        .children(thread);
    let why = ask.reason.map(|why| {
        div()
            .mt(px(2.))
            .text_size(text_px(12.))
            .text_color(color::ink_faint())
            .child(reason(why))
    });
    let target = (!ask.pattern.is_empty()).then(|| {
        wheel::nested(
            div()
                .id("permit-target")
                .mt(px(8.))
                .max_h(px(128.))
                .overflow_y_scroll()
                .rounded(corner_px(6.))
                .bg(color::raised())
                .px(px(10.))
                .py(px(6.))
                .font_family(type_::code_font())
                .text_size(text_px(12.))
                .text_color(color::ink())
                .child(ask.pattern.clone()),
        )
    });

    div().px(px(14.)).child(header).children(why).children(target)
}

fn mark(icon: &'static str, tone: Hsla) -> Svg {
    svg()
        .path(icon)
        .flex_shrink_0()
        .size(icon_px(15.))
        .mt(px(3.))
        .text_color(tone)
}

fn answers(shell: &Shell, request: &Request, cx: &mut Context<Shell>) -> AnyElement {
    let replying = |row: Stateful<Div>, reply: Reply, cx: &mut Context<Shell>| {
        let id = request.id.clone();
        row.on_click(cx.listener(move |shell, _, _, cx| {
            shell.reply_permission(id.clone(), reply.clone(), None, cx);
        }))
    };
    let once = replying(row("permit-once", true), Reply::Once, cx)
        .child(mark("icons/check.svg", color::ok()))
        .child(
            div()
                .font_weight(FontWeight::MEDIUM)
                .text_color(color::ink())
                .child(t("settings.permissions.action.allow")),
        );

    let covers = request.always.iter().map(grant_label).collect::<Vec<_>>().join("; ");
    let always = replying(row("permit-always", false), Reply::Always, cx)
        .child(mark("icons/shield-check.svg", color::ink_muted()))
        .child(
            div()
                .flex_shrink_0()
                .text_color(color::ink())
                .child(t("drift.permission.always")),
        );
    let always = match covers.is_empty() {
        true => always,
        false => control::hinted(always, t_with("drift.permission.alwaysCovers", &[("what", &covers)])).child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .font_family(type_::code_font())
                .text_size(text_px(12.))
                .text_color(color::ink_faint())
                .child(covers),
        ),
    };

    div()
        .flex()
        .flex_col()
        .gap(px(2.))
        .mt(px(8.))
        .px(px(6.))
        .child(once)
        .child(always)
        .child(refusal(shell, cx))
        .into_any_element()
}

/// The refusals, beside what the model is to do instead.
fn refusal(shell: &Shell, cx: &mut Context<Shell>) -> Div {
    let deny = control::button("permit-deny", t("settings.permissions.action.deny"), Tone::Danger)
        .on_click(cx.listener(|shell, _, _, cx| shell.refuse(Reply::Deny, cx)));
    let stop = control::button("permit-stop", t("drift.permission.stop"), Tone::Danger)
        .on_click(cx.listener(|shell, _, _, cx| shell.refuse(Reply::Stop, cx)));
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(8.))
        .pl(px(9.))
        .pr(px(4.))
        .py(px(2.))
        .child(
            div()
                .flex()
                .flex_1()
                .items_center()
                .min_w(px(200.))
                .child(mark("icons/x.svg", color::danger()).mt(px(0.)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(text_px(14.))
                        .child(Input::new(&shell.attention.instead).appearance(false)),
                ),
        )
        .child(
            div()
                .flex()
                .ml_auto()
                .gap(px(8.))
                .child(deny)
                .child(control::hinted(stop, t("drift.permission.stopHint"))),
        )
}
