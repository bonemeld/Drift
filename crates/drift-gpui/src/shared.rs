//! What another app shared with Drift, held until the user says which conversation it is for.

use gpui_kit::{
    AnyElement, Context, IntoElement as _, ParentElement as _, StatefulInteractiveElement as _, Styled as _, Task,
    Window, div,
};

use crate::app::Shell;
use crate::design::{color, control, control::Tone, corner_px, px, text_px};
use crate::host::files::File;
use crate::i18n::t;

pub struct Shared {
    pub text: Option<String>,
    pub files: Vec<File>,
}

impl Shell {
    /// Puts what was shared into the draft of the conversation just opened.
    pub fn put_shared(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Shared { text, files }) = self.shared.take() else {
            return;
        };
        if !files.is_empty() {
            self.attach(Task::ready(files), cx);
        }
        if let Some(text) = text {
            let draft = self.drafts.at().to_string();
            let joined = |draft: &str| match draft.is_empty() {
                true => text,
                false => format!("{draft}\n{text}"),
            };
            self.edit_draft(&draft, joined, window, cx);
        }
    }

    /// Over the sidebar's list while something shared waits for its conversation.
    pub fn render_shared(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.shared.as_ref()?;
        let cancel = control::button("shared-cancel", t("common.cancel"), Tone::Plain).on_click(cx.listener(
            |shell, _, _, cx| {
                shell.shared = None;
                cx.notify();
            },
        ));
        let bar = div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap(px(12.))
            .mx(px(8.))
            .mb(px(8.))
            .p(px(12.))
            .rounded(corner_px(10.))
            .bg(color::raised())
            .text_size(text_px(13.))
            .child(div().flex_1().min_w_0().child(t("drift.shared.choose")))
            .child(cancel);
        Some(bar.into_any_element())
    }
}
