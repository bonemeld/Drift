//! A thread spawned from another starts with a copy of that conversation, folded behind one line that names it.

use drift_types::session::Message;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, StatefulInteractiveElement as _,
    Styled as _, div,
};

use super::{Scene, Transcript};
use crate::design::{Cut as _, color, motion, px, text_px};
use crate::i18n::t_with;

/// What a spawned thread's record says of its start.
#[derive(Clone, PartialEq)]
pub struct Spawned {
    pub created_at: i64,
    /// It carries a copy of the conversation it came from, whose messages keep their own, older times.
    pub copied: bool,
    /// The title of that conversation.
    pub source: String,
}

impl Spawned {
    fn holds(&self, message: &Message) -> bool {
        self.copied && message.created_at < self.created_at
    }
}

impl Transcript {
    pub fn set_spawned(&mut self, spawned: Option<Spawned>, cx: &mut Context<Self>) {
        if self.spawned != spawned {
            self.spawned = spawned;
            self.remeasure_all(cx);
        }
    }

    /// Whether the message at `index` was copied from the conversation this one came from.
    pub(super) fn copied(&self, index: usize) -> bool {
        let message = self.messages.get(index);
        message.is_some_and(|message| {
            self.spawned
                .as_ref()
                .is_some_and(|spawned| spawned.holds(&message.info))
        })
    }

    /// Copied, and folded away: only once the thread's own first message is there to hold the line that opens it.
    pub(super) fn folded_away(&self, index: usize) -> bool {
        !self.copy_shown && self.copied(index) && !self.copied(self.messages.len() - 1)
    }

    /// The thread's own first message, the instruction it was given.
    pub(super) fn own_start(&self, index: usize) -> bool {
        let first = match index {
            0 => !self.earlier,
            _ => self.copied(index - 1),
        };
        self.spawned.is_some() && first && !self.copied(index)
    }

    pub(super) fn show_copy(&mut self, shown: bool, cx: &mut Context<Self>) {
        if self.copy_shown != shown {
            self.copy_shown = shown;
            self.remeasure_all(cx);
        }
    }

    fn remeasure_all(&self, cx: &mut Context<Self>) {
        self.scroller
            .update(cx, |scroller, cx| scroller.remeasure_items(0..self.rows, cx));
        cx.notify();
    }
}

/// The line over the first message shown that folds the copied ones away or brings them back.
pub fn line(scene: &Scene, index: usize) -> Option<AnyElement> {
    let transcript = scene.transcript;
    let shown = transcript.copy_shown;
    let here = match shown {
        true => index == 0 && transcript.copied(0),
        false => index > 0 && transcript.own_start(index),
    };
    let spawned = transcript.spawned.as_ref().filter(|_| here)?;
    let rule = || div().flex_1().h(px(1.)).bg(color::edge());
    let entity = scene.entity.clone();
    let words = div()
        .flex()
        .min_w_0()
        .items_center()
        .gap(px(6.))
        .child(motion::chevron(shown, 12., color::ink_faint()))
        .child(
            div()
                .min_w_0()
                .truncate()
                .cut(t_with("drift.chat.spawned.copy", &[("title", &spawned.source)])),
        );
    Some(
        div()
            .id("copied-conversation")
            .flex()
            .w_full()
            .items_center()
            .gap(px(12.))
            .py(px(4.))
            .mb(px(16.))
            .cursor_pointer()
            .text_size(text_px(12.))
            .text_color(color::ink_faint())
            .hover(|line| line.text_color(color::ink_muted()))
            .on_click(move |_, _, cx| entity.update(cx, |transcript, cx| transcript.show_copy(!shown, cx)))
            .child(rule())
            .child(words)
            .child(rule())
            .into_any_element(),
    )
}
