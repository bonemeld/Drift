//! The pane with no conversation open: the mascot swimming, what to do first, and a line picked afresh each time.

use gpui_kit::{
    AnyElement, Context, Div, IntoElement as _, ParentElement as _, StatefulInteractiveElement as _, Styled as _, div,
};

use crate::app::Shell;
use crate::design::{color, control, motion, px, slim, text_px, touch};
use crate::i18n::{find, t};
use crate::mascot::mascot;
use crate::settings::Section;

const LINES: i64 = 12;

/// Which of the lines to show, by the clock.
pub fn line() -> i64 {
    crate::clock::now_ms() % LINES + 1
}

fn small(ink: gpui_kit::Hsla, size: f32, text: &str) -> Div {
    div()
        .text_size(text_px(size))
        .text_color(ink)
        .text_center()
        .child(text.to_string())
}

/// What is asked of a user, a new one's two steps first: a folder to work in, then a model to talk to.
fn step(shell: &Shell, cx: &mut Context<Shell>) -> (&'static str, AnyElement) {
    if shell.workspaces.is_empty() {
        let add = control::button("empty-workspace", t("drift.sidebar.addWorkspace"), control::Tone::Plain)
            .on_click(cx.listener(|shell, _, window, cx| shell.add_workspace(window, cx)));
        return ("drift.chat.empty.firstWorkspace", add.into_any_element());
    }
    if shell.selected_workspace.is_some() && shell.needs_model(None) {
        let connect = control::button("empty-model", t("drift.chat.empty.connectModel"), control::Tone::Plain)
            .on_click(cx.listener(|shell, _, window, cx| shell.open_settings(Section::Providers, window, cx)));
        return ("drift.chat.empty.connectProvider", connect.into_any_element());
    }
    let line = find(&format!("drift.chat.empty.quote{}", shell.line)).unwrap_or_default();
    let line = small(color::ink_faint(), 12., line).into_any_element();
    match shell.selected_workspace {
        Some(_) => ("drift.chat.empty.promptHint", line),
        None => ("drift.chat.empty.noWorkspace", line),
    }
}

pub fn render(shell: &Shell, cx: &mut Context<Shell>) -> AnyElement {
    let pane = div()
        .flex()
        .flex_1()
        .min_h_0()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(12.))
        .px(px(24.))
        .child(mascot(shell.prefs.splash.mascot));
    if !shell.loaded {
        return pane.into_any_element();
    }
    let (hint, next) = step(shell, cx);
    // The header of a phone has no room to say where a new conversation goes.
    let place = shell.selected_workspace.as_deref().filter(|_| slim());
    let place = place.and_then(|id| shell.workspace(id)).map(|entry| {
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .text_size(text_px(16.))
            .text_color(color::ink())
            .child(crate::sidebar::tile(
                &entry.info.name,
                &entry.info.path,
                entry.icon.as_ref(),
                20.,
            ))
            .child(entry.info.name.clone())
    });
    // Which key sends is nothing to a finger.
    let said_so = !touch() || hint != "drift.chat.empty.promptHint";
    let said = div()
        .flex()
        .flex_col()
        .items_center()
        .gap(px(12.))
        .children(place)
        .children(said_so.then(|| small(color::ink_muted(), 14., t(hint)).max_w(px(448.))))
        .child(next);
    pane.child(motion::fade_in(said, hint, motion::ENTER))
        .into_any_element()
}
