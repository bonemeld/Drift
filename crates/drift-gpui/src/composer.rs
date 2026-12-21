//! The composer: the text box, and under it the agent, model and level, then attach and send or stop.

use gpui_kit::base::Popup;
use gpui_kit::component::input::Textarea;
use gpui_kit::{
    Anchor, AnyElement, Context, Focusable as _, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, prelude::FluentBuilder as _, px, svg,
};

use crate::app::Shell;
use crate::design::control::{self, Tone};
use crate::design::{color, motion};
use crate::i18n::{t, t_with};
use crate::slash;
use crate::transcript::COLUMN;

pub fn render(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) -> impl IntoElement {
    let cards = crate::attention::render(shell, window, cx);
    let open = shell.open_session(cx);
    let running = open.as_deref().is_some_and(|id| shell.running.contains(id));
    let ready = open.is_some() || shell.selected_workspace.is_some();
    let placeholder = match (ready, running) {
        (false, _) => "Select a workspace to start",
        (true, true) => "Steer...",
        (true, false) => "Ask anything...",
    };
    if shell.placeholder != placeholder {
        shell.placeholder = placeholder;
        shell
            .composer
            .update(cx, |composer, cx| composer.set_placeholder(placeholder, window, cx));
    }
    let typed = !shell.composer.read(cx).value().trim().is_empty();
    let focused = shell.composer.read(cx).focus_handle(cx).is_focused(window);

    let connected = shell.choice(open.as_deref()).model.is_some() || shell.providers.is_empty();
    let model = match connected {
        true => shell.model_picker.clone().into_any_element(),
        false => connect_model().into_any_element(),
    };

    let send = div()
        .id("send")
        .flex()
        .items_center()
        .justify_center()
        .size(px(28.))
        .rounded(px(6.))
        .cursor_pointer()
        .hover(|button| button.bg(color::raised()))
        .map(|button| match running && !typed {
            true => button
                .on_click(cx.listener(|shell, _, _, cx| shell.stop(cx)))
                .child(svg().path("icons/square.svg").size(px(12.)).text_color(color::ink())),
            false => button
                .on_click(cx.listener(|shell, _, window, cx| shell.send(window, cx)))
                .child(svg().path("icons/arrow-up.svg").size(px(16.)).text_color(match typed {
                    true => color::accent(),
                    false => color::ink_faint(),
                })),
        });

    let toolbar = div()
        .flex()
        .items_center()
        .gap(px(2.))
        .px(px(10.))
        .pb(px(8.))
        .child(shell.agent_picker.clone())
        .child(model)
        .child(shell.level_picker.clone())
        .child(div().flex_1())
        .child(icon_button("icons/shield-check.svg"))
        .child(icon_button("icons/paperclip.svg"))
        .child(send);

    let notice = shell.notice.as_ref().map(|notice| {
        let line = div()
            .w_full()
            .max_w(px(COLUMN))
            .px(px(16.))
            .pb(px(8.))
            .text_size(px(12.))
            .text_color(match notice.error {
                true => color::danger(),
                false => color::ink_muted(),
            })
            .child(notice.text.clone());
        motion::fade_in(line, "notice", motion::ENTER)
    });
    let undone = undone_card(shell, cx);

    let menu = shell.slash_menu(cx).filter(slash::Menu::open);
    let panel = menu.as_ref().map(|menu| slash::render(shell, menu, cx));
    let field = div()
        .w_full()
        .max_w(px(COLUMN))
        .rounded(px(16.))
        .border_1()
        .border_color(match focused {
            true => color::edge_strong(),
            false => color::edge(),
        })
        .bg(color::surface())
        .child(
            div()
                .px(px(16.))
                .pt(px(12.))
                .pb(px(4.))
                .text_size(px(14.8))
                .line_height(px(22.2))
                .child(Textarea::new(&shell.composer).appearance(false).disabled(!ready)),
        )
        .child(toolbar);
    let field = match menu.is_some() {
        true => slash::keys(field, cx),
        false => field,
    };

    div()
        .flex_shrink_0()
        .px(px(16.))
        .pb(px(16.))
        .flex()
        .flex_col()
        .items_center()
        .children(notice)
        .children(undone)
        .children(cards)
        .child(
            div().w_full().max_w(px(COLUMN)).child(
                Popup::new("slash", field)
                    .anchor(Anchor::BottomLeft)
                    .offset(px(8.))
                    .when_some(panel, |popup, panel| popup.content(panel)),
            ),
        )
}

/// The prompts an undo hid, newest first, each one click from coming back.
fn undone_card(shell: &Shell, cx: &mut Context<Shell>) -> Option<AnyElement> {
    let undone = shell.transcript.read(cx).undone();
    let (_, newest) = undone.first()?;
    let open = shell.undone_open;
    let count = undone.len().to_string();
    let key = match undone.len() {
        1 => "session.revertDock.summary.one",
        _ => "session.revertDock.summary.other",
    };
    let preview = (!open).then(|| {
        div()
            .flex_1()
            .min_w_0()
            .truncate()
            .text_color(color::ink_faint())
            .child(newest.split_whitespace().collect::<Vec<_>>().join(" "))
    });
    let chevron = match open {
        true => "icons/chevron-down.svg",
        false => "icons/chevron-right.svg",
    };
    let header = div()
        .id("undone-header")
        .flex()
        .items_center()
        .gap(px(8.))
        .px(px(12.))
        .py(px(6.))
        .cursor_pointer()
        .text_color(color::ink_muted())
        .on_click(cx.listener(|shell, _, _, cx| {
            shell.undone_open = !shell.undone_open;
            cx.notify();
        }))
        .child(svg().path(chevron).size(px(12.)).text_color(color::ink_faint()))
        .child(div().flex_shrink_0().child(t_with(key, &[("count", &count)])))
        .children(preview);
    let rows = undone.into_iter().map(|(id, text)| {
        let restore = control::button(
            SharedString::from(format!("restore-{id}")),
            t("session.revertDock.restore"),
            Tone::Plain,
        )
        .on_click(cx.listener(move |shell, _, window, cx| shell.restore(&id, window, cx)));
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(8.))
            .py(px(4.))
            .text_size(px(12.))
            .text_color(color::ink_muted())
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(text.split_whitespace().collect::<Vec<_>>().join(" ")),
            )
            .child(restore)
    });

    Some(
        div()
            .w_full()
            .max_w(px(COLUMN))
            .mb(px(8.))
            .rounded(px(8.))
            .border_1()
            .border_color(color::edge())
            .bg(color::surface())
            .text_size(px(14.))
            .child(header)
            .when(open, |card| {
                card.child(div().border_t_1().border_color(color::edge()).p(px(8.)).children(rows))
            })
            .into_any_element(),
    )
}

/// Stands where the model picker would when no provider is connected.
fn connect_model() -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .gap(px(6.))
        .h(px(24.))
        .px(px(8.))
        .rounded(px(6.))
        .hover(|chip| chip.bg(color::raised()))
        .text_size(px(12.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(color::accent())
        .child(svg().path("icons/plug.svg").size(px(14.)).text_color(color::accent()))
        .child(t("drift.chat.empty.connectModel"))
}

fn icon_button(path: &'static str) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .justify_center()
        .size(px(28.))
        .rounded(px(6.))
        .hover(|button| button.bg(color::raised()))
        .child(svg().path(path).size(px(14.)).text_color(color::ink_faint()))
}
