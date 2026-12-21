//! Ultra, below the level picker: on every substantive task the conversation orchestrates subagents. A conversation
//! not started yet keeps the choice until its first prompt goes.

use gpui_kit::Context;

use crate::app::Shell;
use crate::design::color;
use crate::i18n::t;
use crate::picker::Footer;

const ICON: &str = "icons/layers.svg";

impl Shell {
    pub fn ultra_on(&self, open: Option<&str>) -> bool {
        match open {
            Some(id) => self.session(id).is_some_and(|session| session.ultra),
            None => self.ultra_next,
        }
    }

    pub fn toggle_ultra(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.open_session(cx) else {
            self.ultra_next = !self.ultra_next;
            self.refresh_pickers(cx);
            return cx.notify();
        };
        let on = !self.ultra_on(Some(&id));
        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            let set = client.set_ultra(&id, on).await;
            this.update(cx, |this, cx| match set {
                Ok(session) => {
                    this.put_session(&session);
                    this.refresh_pickers(cx);
                    cx.notify();
                }
                Err(error) => this.fail(&error, cx),
            })
            .ok();
        })
        .detach();
    }
}

/// The level chip's mark while Ultra is on, and the switch below the levels.
pub fn level_extras(on: bool) -> (Option<(gpui_kit::SharedString, gpui_kit::Hsla)>, Footer) {
    let mark = on.then(|| (ICON.into(), color::accent()));
    let footer = Footer {
        label: t("drift.ultra.label").into(),
        icon: ICON,
        hint: t(if on { "drift.ultra.on" } else { "drift.ultra.off" }).into(),
        on,
    };
    (mark, footer)
}
