//! The buttons that end the message box: start in a new worktree, stop, and send.

use std::time::Duration;

use gpui_kit::{
    AnyElement, ClickEvent, Context, Hsla, InteractiveElement as _, IntoElement, ParentElement as _, Stateful,
    StatefulInteractiveElement as _, Styled as _, Window, div, prelude::FluentBuilder as _, svg,
};
use web_time::Instant;

use crate::app::Shell;
use crate::design::{color, control, corner_px, icon_px, reach, touch};
use crate::i18n::{t, t_with};
use crate::sidebar::work_text;

/// How long after a turn ends its Stop takes no press, so that a double press stops only the turn.
const ARM: Duration = Duration::from_millis(500);

/// What the buttons keep between draws.
#[derive(Default)]
pub struct Sending {
    /// The next conversation starts in a worktree of its own.
    pub in_worktree: bool,
    /// The conversation last drawn with a turn running, and when that ended.
    busy: Option<String>,
    rested: Option<Instant>,
}

impl Sending {
    fn follow(&mut self, open: Option<&str>, running: bool) {
        match (running, self.busy.as_deref() == open) {
            (true, _) => self.busy = open.map(str::to_string),
            (false, same) => {
                if self.busy.take().is_some() && same {
                    self.rested = Some(Instant::now());
                }
            }
        }
    }

    fn armed(&self) -> bool {
        self.rested.is_none_or(|rested| rested.elapsed() >= ARM)
    }
}

/// `ink` is the icon's colour, and the one it takes under the pointer.
fn square(id: &'static str, icon: &'static str, size: f32, ink: [Hsla; 2]) -> Stateful<gpui_kit::Div> {
    let [ink, lit] = ink;
    div()
        .id(id)
        .group(id)
        .flex()
        .items_center()
        .justify_center()
        .w(reach(28., 30.))
        .h(reach(28., 40.))
        .rounded(corner_px(6.))
        .cursor_pointer()
        .hover(|button| button.bg(color::hover()))
        .child(
            svg()
                .path(icon)
                .size(icon_px(size))
                .text_color(ink)
                .group_hover(id, move |mark| mark.text_color(lit)),
        )
}

/// Before a conversation starts: whether it gets a worktree and a branch of its own.
pub fn worktree(shell: &Shell, cx: &mut Context<Shell>) -> Option<AnyElement> {
    if shell.open_session(cx).is_some() || shell.selected_workspace.is_none() {
        return None;
    }
    let on = shell.sending.in_worktree;
    let ink = if on { color::accent() } else { color::ink_faint() };
    let button = square("worktree", "icons/git-branch.svg", 14., [ink; 2])
        .aria_label(t("drift.worktree.start"))
        .on_click(cx.listener(move |shell, _, _, cx| {
            shell.sending.in_worktree = !on;
            cx.notify();
        }));
    let hint = if on {
        "drift.worktree.startOn"
    } else {
        "drift.worktree.startOff"
    };
    Some(control::hinted(button, t(hint)).into_any_element())
}

/// Stops the running turn alone; once it is idle, the workers and commands it left running.
pub fn stop(shell: &mut Shell, open: Option<&str>, running: bool, cx: &mut Context<Shell>) -> Option<AnyElement> {
    shell.sending.follow(open, running);
    let left = shell.work.background(open?);
    let ink = [color::ink_muted(), color::danger()];
    if running {
        let button = square("stop", "icons/stop.svg", 14., ink).on_click(cx.listener(|shell, _, _, cx| shell.stop(cx)));
        return Some(control::hinted(button, t("prompt.action.stop")).into_any_element());
    }
    let work = work_text(left)?;
    let button = square("stop-work", "icons/stop.svg", 14., ink).on_click(cx.listener(|shell, _, _, cx| {
        if shell.sending.armed() {
            shell.stop_work(cx);
        }
    }));
    Some(control::hinted(button, t_with("drift.stop.work", &[("work", &work)])).into_any_element())
}

/// Send, which steers a running turn; with Alt held, or held by a finger, it queues for after the turn.
pub fn send(typed: bool, running: bool, window: &Window, cx: &mut Context<Shell>) -> AnyElement {
    let queues = running && window.modifiers().alt;
    let ink = if typed { color::accent() } else { color::ink_faint() };
    let icon = if queues {
        "icons/list-plus.svg"
    } else {
        "icons/arrow-up.svg"
    };
    let button = square("send", icon, 16., [ink; 2]).on_click(cx.listener(|shell, event: &ClickEvent, window, cx| {
        match event.modifiers().alt {
            true => shell.send_as(true, window, cx),
            false => shell.send(window, cx),
        }
    }));
    if touch() {
        let shell = cx.weak_entity();
        return button
            .when(running && typed, |button| {
                control::pressed_long(button, move |_, window, cx| {
                    shell.update(cx, |shell, cx| shell.send_as(true, window, cx)).ok();
                })
            })
            .into_any_element();
    }
    let hint = match (queues, running) {
        (true, _) => "drift.prompt.queue",
        (false, true) => "drift.prompt.steerHint",
        (false, false) => "prompt.action.send",
    };
    control::hinted(button, t(hint)).into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_double_press_on_stop_leaves_the_background_work() {
        let mut sending = Sending::default();
        sending.follow(Some("a"), false);
        assert!(sending.armed());
        sending.follow(Some("a"), true);
        sending.follow(Some("a"), false);
        assert!(!sending.armed());
        sending.rested = Some(Instant::now() - ARM);
        assert!(sending.armed());
    }

    #[test]
    fn opening_another_conversation_is_not_a_turn_ending() {
        let mut sending = Sending::default();
        sending.follow(Some("a"), true);
        sending.follow(Some("b"), false);
        assert!(sending.armed());
    }
}
