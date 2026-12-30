//! Auto-accept for the open conversation: the shield the composer has while calls run without asking.

use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement as _, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, div, prelude::FluentBuilder as _, svg,
};

use crate::app::Shell;
use crate::design::{color, control, corner_px, icon_px};
use crate::i18n::t;

impl Shell {
    fn accepts(&self, session: &str) -> bool {
        self.session(session).is_some_and(|session| session.auto_accept)
    }

    /// Switches auto-accept for the open conversation; while it is on for every one there is nothing to switch.
    pub fn toggle_auto_accept(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.open_session(cx).filter(|_| !self.accept_all) else {
            return;
        };
        let on = !self.accepts(&id);
        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            let set = client.set_auto_accept(&id, on).await;
            this.update(cx, |this, cx| match set {
                Ok(session) => {
                    this.put_session(&session);
                    cx.notify();
                }
                Err(error) => this.fail(&error, cx),
            })
            .ok();
        })
        .detach();
    }
}

/// The shield, while requests are accepted unasked; a click ends that for this conversation.
pub fn shield(shell: &Shell, cx: &mut Context<Shell>) -> Option<AnyElement> {
    let open = shell.open_session(cx)?;
    let all = shell.accept_all;
    if !all && !shell.accepts(&open) {
        return None;
    }
    let hint = match all {
        true => "drift.permissions.autoGlobal",
        false => "drift.permissions.autoThread",
    };
    let button = div()
        .id("auto-accept")
        .flex()
        .items_center()
        .justify_center()
        .w(crate::design::reach(28., 30.))
        .h(crate::design::reach(28., 40.))
        .rounded(corner_px(6.))
        .when(!all, |button| {
            button
                .cursor_pointer()
                .hover(|button| button.bg(color::hover()))
                .on_click(cx.listener(|shell, _, _, cx| shell.toggle_auto_accept(cx)))
        })
        .child(
            svg()
                .path("icons/shield-check.svg")
                .size(icon_px(14.))
                .text_color(color::ink_faint()),
        );
    Some(control::hinted(button, t(hint)).into_any_element())
}
