//! The composer: the text box, and under it the agent, model and level, then attach and send or stop.

use gpui_kit::base::Popup;
use gpui_kit::component::input::{Escape, IndentInline, MoveDown, MovePageDown, MovePageUp, MoveUp, Paste, Textarea};
use gpui_kit::{
    Anchor, AnyElement, App, Bounds, Canvas, ClickEvent, Context, Div, Focusable as _, FontWeight,
    InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement as _, Pixels, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, canvas, div, prelude::FluentBuilder as _, svg,
};

use crate::app::Shell;
use crate::design::control::{self, Tone};
use crate::design::{Area, color, corner_px, icon_px, motion, px, reach, slim, text_in, text_px};
use crate::dock::stacked;
use crate::i18n::{t, t_with};
use crate::transcript::{COLUMN, SCROLLBAR};
use crate::{mention, slash};

pub fn render(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) -> impl IntoElement {
    let cards = crate::attention::render(shell, window, cx);
    let open = shell.open_session(cx);
    let running = open.as_deref().is_some_and(|id| shell.running.contains(id));
    let ready = open.is_some() || shell.selected_workspace.is_some();
    let first_workspace = shell.loaded && shell.workspaces.is_empty();
    let no_model = shell.loaded && ready && shell.needs_model(open.as_deref());
    let writable = shell.writable(cx);
    let placeholder: String = match (first_workspace, ready, no_model, running) {
        _ if !shell.loaded => String::new(),
        (true, _, _, _) => t("drift.composer.addWorkspace").into(),
        (false, false, _, _) => t("drift.composer.selectWorkspace").into(),
        (false, true, true, _) => t("drift.composer.connectProvider").into(),
        (false, true, false, true) => format!("{}...", t("drift.prompt.steer")),
        (false, true, false, false) => t("prompt.placeholder.simple").into(),
    };
    if shell.placeholder != placeholder {
        shell.placeholder = placeholder.clone();
        shell
            .composer
            .update(cx, |composer, cx| composer.set_placeholder(placeholder, window, cx));
    }
    // Until there is a workspace and a model, the box takes the user to the step that is missing.
    let first_step = (first_workspace || no_model).then(|| {
        div()
            .id("composer-first-step")
            .absolute()
            .inset_0()
            // A disabled text box swallows every press it can feel.
            .occlude()
            .cursor_pointer()
            .on_click(cx.listener(move |shell, _, window, cx| match first_workspace {
                true => shell.add_workspace(window, cx),
                false => shell.open_settings(crate::settings::Section::Providers, window, cx),
            }))
    });
    let typed = !shell.composer.read(cx).value().trim().is_empty() || !shell.attachments.is_empty();
    let focused = writable && shell.composer.read(cx).focus_handle(cx).is_focused(window);

    let model =
        match shell.needs_model(open.as_deref()) {
            false => shell.model_picker.clone().into_any_element(),
            true => connect_model()
                .on_click(cx.listener(|shell, _, window, cx| {
                    shell.open_settings(crate::settings::Section::Providers, window, cx)
                }))
                .into_any_element(),
        };

    let send = div()
        .id("send")
        .flex()
        .items_center()
        .justify_center()
        .size(reach(28., 40.))
        .rounded(corner_px(6.))
        .cursor_pointer()
        .hover(|button| button.bg(color::hover()))
        .map(|button| match running && !typed {
            true => button.on_click(cx.listener(|shell, _, _, cx| shell.stop(cx))).child(
                svg()
                    .path("icons/square.svg")
                    .size(icon_px(12.))
                    .text_color(color::ink()),
            ),
            false => button
                .on_click(
                    cx.listener(|shell, event: &ClickEvent, window, cx| match event.modifiers().alt {
                        true => shell.send_as(true, window, cx),
                        false => shell.send(window, cx),
                    }),
                )
                .child(
                    svg()
                        .path("icons/arrow-up.svg")
                        .size(icon_px(16.))
                        .text_color(match typed {
                            true => color::accent(),
                            false => color::ink_faint(),
                        }),
                ),
        });

    let slim = slim();
    let voice = crate::voice::button(shell, cx);
    let tools = div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .gap(px(2.))
        .children(crate::accept::shield(shell, cx))
        .children(writable.then(|| {
            control::hinted(
                icon_button("icons/paperclip.svg")
                    .id("attach")
                    .cursor_pointer()
                    .on_click(cx.listener(|shell, _, window, cx| shell.pick_files(window, cx))),
                t("prompt.action.attachFile"),
            )
        }))
        .children(voice)
        .child(send);
    let toolbar = div()
        .flex()
        .items_center()
        .gap(px(2.))
        .px(px(if slim { 6. } else { 10. }))
        .pb(px(if slim { 4. } else { 8. }))
        .child(div().flex_shrink_0().child(shell.agent_picker.clone()))
        .child(div().min_w_0().child(model))
        .child(div().flex_shrink_0().child(shell.level_picker.clone()))
        .child(div().flex_1())
        .child(tools);

    let said = match (shell.reached, &shell.notice) {
        (false, _) => Some((t("drift.host.reconnecting").to_string(), color::warn())),
        (true, Some(notice)) if notice.error => Some((notice.text.clone(), color::danger())),
        (true, notice) => notice.as_ref().map(|notice| (notice.text.clone(), color::ink_muted())),
    };
    let notice = said.map(|(text, tone)| {
        let line = div()
            .w_full()
            .max_w(px(COLUMN))
            .px(px(16.))
            .pb(px(8.))
            .text_size(text_px(12.))
            .text_color(tone)
            .child(text);
        motion::fade_in(line, "notice", motion::ENTER)
    });
    let undone = shell.prefs.cards.revert.then(|| undone_card(shell, cx)).flatten();
    let docks = shell.docks(open.as_deref(), cx);

    let menu = shell.slash_menu(cx).filter(slash::Menu::open);
    let panel = match shell.mention.open() {
        true => Some(mention::render(shell, cx)),
        false => menu.as_ref().map(|menu| slash::render(shell, menu, cx)),
    };
    let drop = (shell.dropping && writable).then(|| {
        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .rounded(corner_px(16.))
            .border_2()
            .border_dashed()
            .border_color(color::accent())
            .bg(color::surface().opacity(0.85))
            .text_size(text_px(14.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(color::accent())
            .child(t("drift.composer.dropFiles"))
    });
    let field = div()
        .relative()
        .w_full()
        .max_w(px(COLUMN))
        .rounded(corner_px(16.))
        .border_1()
        .border_color(match focused {
            true => color::edge_strong(),
            false => color::edge(),
        })
        .bg(match shell.backdrop {
            Some(_) => color::surface().opacity(0.88),
            None => color::surface(),
        })
        .capture_key_down(cx.listener(|shell, event: &KeyDownEvent, window, cx| {
            let keys = &event.keystroke;
            if keys.key == "enter" && keys.modifiers.alt && !keys.modifiers.control {
                cx.stop_propagation();
                shell.send_as(true, window, cx);
            } else if shell.answer_key(event, window, cx) {
                cx.stop_propagation();
            }
        }))
        .capture_action(cx.listener(|shell, _: &Paste, _, cx| {
            if shell.paste_image(cx) {
                cx.stop_propagation();
            }
        }))
        .children(crate::attach::chips(shell, cx))
        .children(crate::voice::status(shell, cx))
        .child(
            div()
                .id("composer-text")
                .cursor_text()
                .when(writable, |text| {
                    text.on_click(cx.listener(|shell, _, window, cx| {
                        shell.composer.update(cx, |composer, cx| composer.focus(window, cx));
                    }))
                })
                .relative()
                .px(px(16.))
                .pt(px(12.))
                .pb(px(4.))
                .text_size(text_in(Area::Composer, 14.8))
                .line_height(text_in(Area::Composer, 22.2))
                .flex()
                .items_end()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(Textarea::new(&shell.composer).appearance(false).disabled(!writable)),
                )
                .children(first_step),
        )
        .child(toolbar)
        .children(drop);
    let field = field
        .capture_action(cx.listener(|shell, _: &MovePageUp, window, cx| shell.page(true, window, cx)))
        .capture_action(cx.listener(|shell, _: &MovePageDown, window, cx| shell.page(false, window, cx)));
    let field = match (panel.is_some(), shell.aside.is_some()) {
        (true, _) => menu_keys(field, cx),
        (false, true) => field.capture_action(cx.listener(|shell, _: &Escape, _, cx| {
            cx.stop_propagation();
            shell.close_aside(cx);
        })),
        (false, false) => field
            .capture_action(cx.listener(|shell, _: &MoveUp, window, cx| {
                if shell.recall_sent(true, window, cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|shell, _: &MoveDown, window, cx| {
                if shell.recall_sent(false, window, cx) {
                    cx.stop_propagation();
                }
            })),
    };

    div()
        .relative()
        .children(open.is_some().then(|| cover(shell)))
        .child(measured(shell).absolute().inset_0())
        .pt(px(16.))
        .flex_shrink_0()
        .px(px(if slim { 8. } else { 16. }))
        .pb(px(if slim { 8. } else { 16. }))
        .flex()
        .flex_col()
        .items_center()
        .children(notice)
        .children(crate::queue::render(shell, open.as_deref(), cx))
        .children(crate::aside::render(shell, open.as_deref(), cx))
        .children(docks)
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

/// Over the messages the composer hides what passes under it and takes the presses; the wheel still scrolls them.
fn cover(shell: &Shell) -> impl IntoElement + use<> {
    div()
        .absolute()
        .inset_0()
        .right(gpui_kit::px(SCROLLBAR))
        .bg(match shell.backdrop {
            Some(_) => color::bg().opacity(0.85),
            None => color::bg(),
        })
        .block_mouse_except_scroll()
}

/// Tells the messages how much of them the composer lies over.
fn measured(shell: &Shell) -> Canvas<()> {
    let transcript = shell.transcript.downgrade();
    let measure = move |bounds: Bounds<Pixels>, _: &mut Window, cx: &mut App| {
        let height = bounds.size.height;
        let changed = transcript.read_with(cx, |transcript, _| transcript.covered() != height);
        if changed.unwrap_or(false) {
            let transcript = transcript.clone();
            cx.defer(move |cx| {
                transcript
                    .update(cx, |transcript, cx| transcript.cover(height, cx))
                    .ok();
            });
        }
    };
    canvas(measure, |_, (), _, _| {})
}

impl Shell {
    fn page(&self, up: bool, window: &Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        let bounds = self.transcript.read(cx).bounds();
        crate::transcript::Transcript::page(bounds, up, window, cx);
    }
}

/// The keys a list over the composer takes while it is up: Up, Down, Tab and Escape; Enter comes through `send`.
fn menu_keys(field: Div, cx: &mut Context<Shell>) -> Div {
    field
        .capture_action(cx.listener(|shell, _: &MoveUp, _, cx| {
            cx.stop_propagation();
            match shell.mention.open() {
                true => shell.mention_step(-1, cx),
                false => shell.slash_step(-1, cx),
            }
        }))
        .capture_action(cx.listener(|shell, _: &MoveDown, _, cx| {
            cx.stop_propagation();
            match shell.mention.open() {
                true => shell.mention_step(1, cx),
                false => shell.slash_step(1, cx),
            }
        }))
        .capture_action(cx.listener(|shell, _: &IndentInline, window, cx| {
            cx.stop_propagation();
            if !shell.mention_accept(window, cx) {
                shell.slash_complete(window, cx);
            }
        }))
        .capture_action(cx.listener(|shell, _: &Escape, _, cx| {
            cx.stop_propagation();
            match shell.mention.open() {
                true => shell.mention_dismiss(cx),
                false => {
                    shell.slash.dismissed = true;
                    cx.notify();
                }
            }
        }))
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
        .child(motion::chevron(open, 12., color::ink_faint()))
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
            .text_size(text_px(12.))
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
        stacked(div(), shell.prefs.cards.separate)
            .w_full()
            .max_w(px(COLUMN))
            .rounded(corner_px(8.))
            .border_1()
            .border_color(color::edge())
            .bg(color::surface())
            .text_size(text_px(14.))
            .child(header)
            .when(open, |card| {
                card.child(div().border_t_1().border_color(color::edge()).p(px(8.)).children(rows))
            })
            .into_any_element(),
    )
}

/// Stands where the model picker would when no provider is connected.
fn connect_model() -> gpui_kit::Stateful<Div> {
    div()
        .id("connect-model")
        .cursor_pointer()
        .flex()
        .items_center()
        .gap(px(6.))
        .h(px(24.))
        .px(px(8.))
        .rounded(corner_px(6.))
        .hover(|chip| chip.bg(color::hover()))
        .text_size(text_px(12.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(color::accent())
        .child(
            svg()
                .path("icons/plug.svg")
                .size(icon_px(14.))
                .text_color(color::accent()),
        )
        .child(t("drift.chat.empty.connectModel"))
}

fn icon_button(path: &'static str) -> Div {
    div()
        .flex()
        .items_center()
        .justify_center()
        .size(reach(28., 36.))
        .rounded(corner_px(6.))
        .hover(|button| button.bg(color::hover()))
        .child(svg().path(path).size(icon_px(14.)).text_color(color::ink_faint()))
}
