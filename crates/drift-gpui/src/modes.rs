//! The modes below the level picker. Ultra: on every substantive task the conversation orchestrates subagents, at any
//! level; a conversation not started yet keeps the choice until its first prompt goes. Persistent: the model works on
//! until its goal is met, instead of a level, where the model offers it.

use drift_types::catalog::Model;
use gpui_kit::{Context, Hsla, SharedString};

use crate::app::Shell;
use crate::choice::{DEFAULT_LEVEL, PERSISTENT, ULTRA};
use crate::design::color;
use crate::i18n::t;
use crate::picker::Footer;

const LAYERS: &str = "icons/layers.svg";
const INFINITY: &str = "icons/infinity.svg";

impl Shell {
    pub fn ultra_on(&self, open: Option<&str>) -> bool {
        match open {
            Some(id) => self.session(id).is_some_and(|session| session.ultra),
            None => self.ultra_next,
        }
    }

    pub fn toggle_mode(&mut self, mode: &str, cx: &mut Context<Self>) {
        if mode == ULTRA {
            return self.toggle_ultra(cx);
        }
        let open = self.open_session(cx);
        let on = self.choice(open.as_deref()).level(&self.providers) == PERSISTENT;
        self.pick_level(if on { DEFAULT_LEVEL } else { PERSISTENT }, cx);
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

/// The level chip's mark while a mode is on, and the switches below the levels `model` offers.
pub fn level_extras(ultra: bool, level: &str, model: Option<&Model>) -> (Option<(SharedString, Hsla)>, Vec<Footer>) {
    let persistent = level == PERSISTENT;
    let mark = match (persistent, ultra) {
        (true, _) => Some(INFINITY),
        (false, true) => Some(LAYERS),
        (false, false) => None,
    };
    let mut modes = vec![Footer {
        id: ULTRA,
        label: t("drift.ultra.label").into(),
        icon: LAYERS,
        hint: t(if ultra { "drift.ultra.on" } else { "drift.ultra.off" }).into(),
        on: ultra,
    }];
    if model.is_some_and(|model| model.variants.iter().any(|variant| variant.name == PERSISTENT)) {
        modes.push(Footer {
            id: PERSISTENT,
            label: t("drift.reasoning.level.persistent").into(),
            icon: INFINITY,
            hint: t("drift.persistent.hint").into(),
            on: persistent,
        });
    }
    (mark.map(|icon| (icon.into(), color::accent())), modes)
}
