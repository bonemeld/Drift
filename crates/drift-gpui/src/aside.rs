//! `/btw`: a side question on the open conversation, answered over the composer from what the conversation holds.
//! The conversation never sees it; asking again replaces it, and Escape or its close button puts it away.

use gpui_kit::component::text::TextView;
use gpui_kit::{
    AnyElement, Context, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, div, svg,
};

use crate::app::Shell;
use crate::design::{color, control, corner_px, icon_px, motion, px, shimmer, text_px};
use crate::dock::stacked;
use crate::i18n::t;
use crate::transcript::COLUMN;
use crate::wheel;

pub struct Aside {
    session_id: String,
    question: String,
    /// The answer, or why there is none; `None` while the model thinks.
    answer: Option<Result<String, String>>,
    /// Counts questions, so a late answer to one replaced since is dropped.
    asked: u64,
}

impl Shell {
    pub fn ask_aside(&mut self, session_id: String, question: String, cx: &mut Context<Self>) {
        let question = question.trim().to_string();
        if question.is_empty() {
            return self.inform(t("drift.slash.btw.required").into(), cx);
        }
        let asked = self.aside.as_ref().map_or(0, |aside| aside.asked + 1);
        self.aside = Some(Aside {
            session_id: session_id.clone(),
            question: question.clone(),
            answer: None,
            asked,
        });
        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            let answered = client.ask_aside(&session_id, &question).await;
            this.update(cx, |this, cx| {
                if let Some(aside) = this.aside.as_mut().filter(|aside| aside.asked == asked) {
                    aside.answer = Some(answered.map(|answer| answer.answer).map_err(|error| error.to_string()));
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// `--stage aside`: a side question on the open conversation, answered.
    #[cfg(feature = "snapshot")]
    pub fn stage_aside(&mut self, session_id: String, cx: &mut Context<Self>) {
        self.aside = Some(Aside {
            session_id,
            question: "Which file holds the LSP settings?".into(),
            answer: Some(Ok(
                "`~/.config/drift/drift.json`, under **lsp**: the plugin entry names `slangd`.".into(),
            )),
            asked: 0,
        });
        cx.notify();
    }

    pub fn close_aside(&mut self, cx: &mut Context<Self>) {
        self.aside = None;
        cx.notify();
    }
}

/// The open conversation's side question and its answer, over the composer.
pub fn render(shell: &Shell, session_id: Option<&str>, cx: &mut Context<Shell>) -> Option<AnyElement> {
    let aside = shell
        .aside
        .as_ref()
        .filter(|aside| Some(aside.session_id.as_str()) == session_id)?;
    let close = div()
        .id("aside-close")
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .size(px(20.))
        .rounded(corner_px(4.))
        .cursor_pointer()
        .hover(|button| button.bg(color::hover()))
        .on_click(cx.listener(|shell, _, _, cx| shell.close_aside(cx)))
        .child(
            svg()
                .path("icons/x.svg")
                .size(icon_px(14.))
                .text_color(color::ink_faint()),
        );
    let head = div()
        .flex()
        .items_start()
        .gap(px(8.))
        .px(px(12.))
        .pt(px(8.))
        .text_size(text_px(12.))
        .child(
            div()
                .flex_shrink_0()
                .font_weight(FontWeight::MEDIUM)
                .text_color(color::accent())
                .child(t("drift.aside.title")),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_color(color::ink_muted())
                .child(aside.question.clone()),
        )
        .child(control::hinted(close, t("drift.aside.close")));
    let place = shell.transcript.read(cx).place();
    let said = match &aside.answer {
        None => shimmer(
            div().text_size(text_px(12.)),
            "aside-thinking",
            t("drift.aside.thinking"),
        ),
        Some(Err(why)) => div()
            .text_size(text_px(12.))
            .text_color(color::danger())
            .child(why.clone())
            .into_any_element(),
        Some(Ok(answer)) => div()
            .text_size(text_px(14.))
            .line_height(text_px(22.))
            .text_color(color::ink())
            .child(
                TextView::markdown(
                    SharedString::from(format!("aside-{}", aside.asked)),
                    crate::prose::written(answer),
                )
                .style(shell.transcript.read(cx).style().clone())
                .image_source(move |address| place.source(address))
                .selectable(true),
            )
            .into_any_element(),
    };
    let card = stacked(div(), shell.prefs.cards.separate)
        .id("aside")
        .w_full()
        .max_w(px(COLUMN))
        .rounded(corner_px(8.))
        .border_1()
        .border_color(color::accent().opacity(0.4))
        .bg(color::surface())
        .child(head)
        .child(wheel::nested(
            div()
                .id("aside-answer")
                .max_h(px(320.))
                .overflow_y_scroll()
                .px(px(12.))
                .pt(px(4.))
                .pb(px(10.))
                .child(said),
        ));
    Some(motion::rise_in(card, "aside-in", motion::ENTER).into_any_element())
}
