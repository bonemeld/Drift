//! Prompts waiting for a conversation's turn to end, over the composer: edit one, send it now (it steers), or
//! discard it. Alt+Enter or an Alt-click on send queues the draft instead of steering.

use std::collections::HashMap;

use drift_types::session::Part;
use drift_types::workspace::QueuedPrompt;
use gpui_kit::component::input::{InputEvent, Textarea, TextareaState};
use gpui_kit::{
    AnyElement, AppContext as _, Autocapitalize, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, Window, div, svg,
};

use crate::app::Shell;
use crate::design::control::{self, Tone};
use crate::design::{Cut as _, color, corner_px, icon_px, motion, px, text_px};
use crate::i18n::{t, t_with};
use crate::transcript::COLUMN;

pub struct Queue {
    /// Each conversation's queue as the engine last said it.
    by_session: HashMap<String, Vec<QueuedPrompt>>,
    /// The queued prompt whose text is in the edit box.
    editing: Option<String>,
    input: Entity<TextareaState>,
}

impl Queue {
    pub fn new(window: &mut Window, cx: &mut Context<Shell>) -> (Self, Subscription) {
        let input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(2, 8)
                .submit_on_enter(true)
                .autocorrect(true)
                .autocapitalize(Autocapitalize::Sentences)
        });
        let typing = cx.subscribe_in(&input, window, |shell, _, event: &InputEvent, _, cx| {
            if let InputEvent::PressEnter { shift: false, .. } = event {
                shell.save_queued(cx);
            }
        });
        let queue = Self {
            by_session: HashMap::new(),
            editing: None,
            input,
        };
        (queue, typing)
    }

    /// The engine's whole queue for a conversation; an edit of a prompt that left it is dropped.
    pub fn put(&mut self, session_id: &str, queued: Vec<QueuedPrompt>) {
        if let Some(editing) = &self.editing
            && queued.iter().all(|item| &item.id != editing)
        {
            self.editing = None;
        }
        self.by_session.insert(session_id.to_string(), queued);
    }

    /// `--stage queue|queue-edit`: two made-up queued prompts, one that could not start, the first in the edit box.
    #[cfg(feature = "snapshot")]
    pub fn stage(&mut self, what: &str, session_id: &str, window: &mut Window, cx: &mut Context<Shell>) {
        let queued = serde_json::json!([
            { "id": "q1", "sessionId": session_id, "createdAt": 0,
              "prompt": { "parts": [{ "type": "text", "text": "Then run the gates and tell me what failed." }] } },
            { "id": "q2", "sessionId": session_id, "createdAt": 0, "error": "the model is not connected",
              "prompt": { "parts": [
                  { "type": "text", "text": "Compare it with this screenshot." },
                  { "type": "file", "mime": "image/png", "name": "shot.png", "url": "data:image/png;base64," },
              ] } },
        ]);
        self.put(session_id, serde_json::from_value(queued).expect("a staged queue"));
        if what == "queue-edit" {
            self.editing = Some("q1".into());
            let text = "Then run the gates and tell me what failed.";
            self.input.update(cx, |input, cx| input.set_value(text, window, cx));
        }
    }

    fn item(&self, id: &str) -> Option<&QueuedPrompt> {
        self.by_session.values().flatten().find(|item| item.id == id)
    }
}

fn words(item: &QueuedPrompt) -> String {
    item.prompt
        .parts
        .iter()
        .filter_map(|part| match part {
            Part::Text { text } => Some(text.as_str()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_string()
}

/// A queued prompt's text as its row shows it, with any files it carries counted.
fn shown(item: &QueuedPrompt) -> String {
    let files = item
        .prompt
        .parts
        .iter()
        .filter(|part| matches!(part, Part::File { .. }))
        .count();
    let counted = (files > 0).then(|| t_with("drift.queue.files", &[("count", &files.to_string())]));
    [Some(words(item)), counted]
        .into_iter()
        .flatten()
        .filter(|said| !said.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

impl Shell {
    pub fn read_queue(&mut self, session_id: String, cx: &mut Context<Self>) {
        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            let queued = client.queued(&session_id).await;
            this.update(cx, |this, cx| match queued {
                Ok(queued) => {
                    this.queue.put(&session_id, queued);
                    cx.notify();
                }
                Err(error) => this.fail(&error, cx),
            })
            .ok();
        })
        .detach();
    }

    fn edit_queued(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(text) = self.queue.item(&id).map(words) else {
            return;
        };
        self.queue.editing = Some(id);
        self.queue.input.update(cx, |input, cx| {
            input.set_value(text, window, cx);
            input.focus(window, cx);
        });
        cx.notify();
    }

    fn cancel_queued_edit(&mut self, cx: &mut Context<Self>) {
        self.queue.editing = None;
        cx.notify();
    }

    /// Puts the edit box's text in place of the queued prompt's, keeping its files.
    fn save_queued(&mut self, cx: &mut Context<Self>) {
        let Some(item) = self.queue.editing.take().and_then(|id| self.queue.item(&id).cloned()) else {
            return;
        };
        let text = self.queue.input.read(cx).value().trim().to_string();
        let files = item
            .prompt
            .parts
            .iter()
            .filter(|part| !matches!(part, Part::Text { .. }))
            .cloned();
        let parts = (!text.is_empty())
            .then_some(Part::Text { text })
            .into_iter()
            .chain(files)
            .collect();
        let prompt = drift_types::turn::Prompt { parts, ..item.prompt };
        self.queue_call(cx, async move |client| client.edit_queued(&item.id, &prompt).await);
        cx.notify();
    }

    fn send_queued(&mut self, id: String, cx: &mut Context<Self>) {
        self.queue_call(cx, async move |client| client.send_queued(&id).await.map(drop));
    }

    fn discard_queued(&mut self, id: String, cx: &mut Context<Self>) {
        self.queue_call(cx, async move |client| client.discard_queued(&id).await);
    }

    /// One change to a queue; the engine's `queue.updated` brings the result, so only a refusal is handled here.
    fn queue_call(
        &self,
        cx: &mut Context<Self>,
        call: impl AsyncFnOnce(crate::engine::Client) -> Result<(), crate::engine::Error> + 'static,
    ) {
        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            if let Err(error) = call(client).await {
                this.update(cx, |this, cx| this.fail(&error, cx)).ok();
            }
        })
        .detach();
    }
}

fn action(id: String, icon: &'static str, hint: &'static str) -> gpui_kit::Stateful<gpui_kit::Div> {
    let button = div()
        .id(SharedString::from(id))
        .flex()
        .items_center()
        .justify_center()
        .size(px(24.))
        .rounded(corner_px(4.))
        .cursor_pointer()
        .hover(|button| button.bg(color::hover()))
        .child(svg().path(icon).size(icon_px(14.)).text_color(color::ink_faint()));
    control::hinted(button, t(hint))
}

fn row(shell: &Shell, item: &QueuedPrompt, cx: &mut Context<Shell>) -> AnyElement {
    let editing = shell.queue.editing.as_deref() == Some(item.id.as_str());
    let body = match editing {
        true => editor(shell, cx),
        false => {
            let (edit, send, discard) = (item.id.clone(), item.id.clone(), item.id.clone());
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(
                    div()
                        .flex_shrink_0()
                        .text_color(color::ink_faint())
                        .child(t("drift.queue.label")),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_color(color::ink_muted())
                        .cut(shown(item)),
                )
                .child(
                    action(format!("queue-edit-{edit}"), "icons/square-pen.svg", "drift.queue.edit")
                        .on_click(cx.listener(move |shell, _, window, cx| shell.edit_queued(edit.clone(), window, cx))),
                )
                .child(
                    action(
                        format!("queue-send-{send}"),
                        "icons/arrow-up.svg",
                        "drift.queue.sendNow",
                    )
                    .on_click(cx.listener(move |shell, _, _, cx| shell.send_queued(send.clone(), cx))),
                )
                .child(
                    action(
                        format!("queue-discard-{discard}"),
                        "icons/trash.svg",
                        "drift.queue.discard",
                    )
                    .on_click(cx.listener(move |shell, _, _, cx| shell.discard_queued(discard.clone(), cx))),
                )
                .into_any_element()
        }
    };
    let failed = item.error.as_ref().map(|reason| {
        div()
            .mt(px(4.))
            .text_color(color::danger())
            .child(t_with("drift.queue.failed", &[("reason", reason)]))
    });
    div()
        .rounded(corner_px(8.))
        .border_1()
        .border_color(color::edge())
        .bg(color::surface())
        .px(px(12.))
        .py(px(8.))
        .text_size(text_px(12.))
        .child(body)
        .children(failed)
        .into_any_element()
}

fn editor(shell: &Shell, cx: &mut Context<Shell>) -> AnyElement {
    let buttons = div()
        .mt(px(6.))
        .flex()
        .justify_end()
        .gap(px(8.))
        .child(
            control::button("queue-cancel", t("drift.queue.cancel"), Tone::Plain)
                .on_click(cx.listener(|shell, _, _, cx| shell.cancel_queued_edit(cx))),
        )
        .child(
            control::button("queue-save", t("drift.queue.save"), Tone::Primary)
                .on_click(cx.listener(|shell, _, _, cx| shell.save_queued(cx))),
        );
    div()
        .child(
            div()
                .rounded(corner_px(6.))
                .border_1()
                .border_color(color::edge())
                .bg(color::bg())
                .px(px(8.))
                .py(px(6.))
                .text_size(text_px(12.))
                .child(Textarea::new(&shell.queue.input).appearance(false)),
        )
        .child(buttons)
        .into_any_element()
}

/// The open conversation's queue over the composer, first to start first.
pub fn render(shell: &Shell, session_id: Option<&str>, cx: &mut Context<Shell>) -> Option<AnyElement> {
    let queued = shell
        .queue
        .by_session
        .get(session_id?)
        .filter(|queued| !queued.is_empty())?;
    let rows: Vec<AnyElement> = queued.iter().map(|item| row(shell, item, cx)).collect();
    let list = div()
        .w_full()
        .max_w(px(COLUMN))
        .mb(px(8.))
        .flex()
        .flex_col()
        .gap(px(4.))
        .children(rows);
    Some(motion::rise_in(list, "queue", motion::ENTER).into_any_element())
}
