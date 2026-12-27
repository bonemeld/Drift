//! What waits on the user, from every conversation: a call asking leave and a question asking an answer, as cards
//! over the composer.

use std::collections::HashMap;

use drift_types::event::Event;
use drift_types::permission::{Grant, Reply, Request as PermissionRequest};
use drift_types::question::{Question, Request as QuestionRequest};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{
    AnyElement, AppContext as _, Autocapitalize, Context, Div, Entity, InteractiveElement as _, IntoElement as _,
    KeyDownEvent, ParentElement as _, SharedString, Stateful, StatefulInteractiveElement as _, Styled as _,
    Subscription, Window, div,
};

use crate::app::Shell;
use crate::design::{color, control, corner_px, px, reach, text_px};
use crate::i18n::{reword, t, t_with};

mod permission;
mod question;

/// What a conversation waits on the user for, as its sidebar row says.
#[derive(Clone, Copy, PartialEq)]
pub enum Waiting {
    Permission,
    Answer,
}

/// The answer being made to one question of a request.
#[derive(Clone, Default)]
struct Draft {
    selected: Vec<String>,
    custom: String,
    custom_selected: bool,
}

impl Draft {
    fn answer(&self) -> Vec<String> {
        let custom = self.custom.trim();
        let typed = (self.custom_selected && !custom.is_empty()).then(|| custom.to_string());
        self.selected.iter().cloned().chain(typed).collect()
    }
}

/// How far the user is through one request's questions.
#[derive(Default)]
struct Progress {
    step: usize,
    drafts: Vec<Draft>,
    folded: bool,
    sending: bool,
    failed: bool,
    /// An async answer already sent once: a retry sends the same, since the first may have arrived.
    sent: Option<Vec<Vec<String>>>,
}

impl Progress {
    fn draft(&self) -> Draft {
        self.drafts.get(self.step).cloned().unwrap_or_default()
    }

    fn locked(&self) -> bool {
        self.sending || self.sent.is_some()
    }
}

pub struct Attention {
    pub permissions: Vec<PermissionRequest>,
    pub questions: Vec<QuestionRequest>,
    /// The question on show, when the user picked one other than the oldest.
    focused: Option<String>,
    progress: HashMap<String, Progress>,
    custom: Entity<InputState>,
    /// The request and step whose typed answer the input holds.
    custom_for: Option<(String, usize)>,
    /// What to do instead of the refused call, and the permission it is being typed for.
    instead: Entity<InputState>,
    instead_for: Option<String>,
}

impl Attention {
    pub fn reword(&self, window: &mut Window, cx: &mut Context<Shell>) {
        reword(&self.custom, "drift.question.customPlaceholder", window, cx);
        reword(&self.instead, "drift.permission.instead", window, cx);
    }

    pub fn new(window: &mut Window, cx: &mut Context<Shell>) -> (Self, [Subscription; 2]) {
        let custom = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t("drift.question.customPlaceholder"))
                .autocorrect(true)
                .autocapitalize(Autocapitalize::Sentences)
        });
        let typing = cx.subscribe_in(&custom, window, |shell, input, event: &InputEvent, _, cx| match event {
            InputEvent::Change => {
                let value = input.read(cx).value().to_string();
                shell.attention.typed(value);
                cx.notify();
            }
            InputEvent::Focus => {
                shell.attention.choose_typed();
                cx.notify();
            }
            InputEvent::PressEnter { shift: false, .. } => shell.advance_question(cx),
            _ => {}
        });
        let instead = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t("drift.permission.instead"))
                .autocorrect(true)
                .autocapitalize(Autocapitalize::Sentences)
        });
        let refusing = cx.subscribe(&instead, |shell, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::PressEnter { shift: false, .. }) {
                shell.refuse(Reply::Deny, cx);
            }
        });
        let attention = Self {
            permissions: Vec::new(),
            questions: Vec::new(),
            focused: None,
            progress: HashMap::new(),
            custom,
            custom_for: None,
            instead,
            instead_for: None,
        };

        (attention, [typing, refusing])
    }

    pub fn waiting(&self, session_id: &str) -> Option<Waiting> {
        if self.permissions.iter().any(|request| request.session_id == session_id) {
            return Some(Waiting::Permission);
        }
        let asked = self.questions.iter().any(|request| request.session_id == session_id);
        asked.then_some(Waiting::Answer)
    }

    /// Everything waiting, as the engine lists it: at start, and after falling too far behind to replay.
    pub fn set(&mut self, permissions: Vec<PermissionRequest>, questions: Vec<QuestionRequest>) {
        self.permissions = permissions;
        self.questions = questions;
        let waiting = &self.questions;
        self.progress
            .retain(|id, _| waiting.iter().any(|request| request.id == *id));
    }

    /// Takes in an event about a request; `false` for any other.
    pub fn apply(&mut self, event: &Event) -> bool {
        match event {
            Event::PermissionAsked { request } => {
                self.permissions.retain(|known| known.id != request.id);
                self.permissions.push(request.clone());
            }
            Event::PermissionReplied { request_id, .. } => {
                self.permissions.retain(|known| known.id != *request_id);
            }
            Event::QuestionAsked { request } => {
                self.questions.retain(|known| known.id != request.id);
                self.questions.push(request.clone());
            }
            Event::QuestionReplied { request_id, .. } => {
                self.questions.retain(|known| known.id != *request_id);
                self.progress.remove(request_id);
            }
            _ => return false,
        }
        true
    }

    /// Puts a made-up request in front, so its card can be drawn without a model asking.
    #[cfg(feature = "snapshot")]
    pub fn stage(&mut self, what: &str, session_id: &str) {
        use serde_json::json;
        let base = json!({ "id": "staged", "sessionId": session_id, "messageId": "m", "callId": "c", "createdAt": 0 });
        let with = |extra: serde_json::Value| {
            let mut request = base.clone();
            request
                .as_object_mut()
                .expect("an object")
                .extend(extra.as_object().cloned().unwrap_or_default());
            request
        };
        if what == "permission" {
            let request = with(json!({
                "tool": "edit", "kind": "edit", "pattern": "src/ui/sidebar.rs", "title": "Edit sidebar.rs",
                "reason": "outside",
                "diff": "--- a/src/ui/sidebar.rs\n+++ b/src/ui/sidebar.rs\n@@ -12,5 +12,6 @@\n fn render() {\n-    let width = 240.;\n+    let width = 256.;\n+    let folded = false;\n     draw(width);\n }\n",
                "always": [{ "grant": "exact", "kind": "edit", "target": "src/ui/sidebar.rs" }],
            }));
            self.permissions = serde_json::from_value(json!([request])).expect("a staged permission");
        } else if matches!(what, "question" | "questions" | "async") {
            let request = with(json!({
                "async": what == "async",
                "questions": [
                    { "question": "Which transport should the phone use first?", "header": "Transport",
                      "options": [
                          { "label": "WebSocket (Recommended)", "description": "One socket for requests and events; works through the relay as it is." },
                          { "label": "HTTP and SSE", "description": "Plain requests with a one-way event stream." },
                      ] },
                    { "question": "Which platforms ship in 3.0?", "header": "Platforms", "multiple": true,
                      "options": [{ "label": "Windows" }, { "label": "Android" }] },
                ],
            }));
            let mut waiting = vec![request];
            if what == "questions" {
                waiting.push(with(json!({ "id": "staged-2", "questions": [] })));
            }
            self.questions = serde_json::from_value(json!(waiting)).expect("staged questions");
        }
    }

    /// The question on show: the one picked, else the oldest.
    fn question(&self) -> Option<&QuestionRequest> {
        let picked = self.focused.as_deref();
        self.questions
            .iter()
            .find(|request| Some(request.id.as_str()) == picked)
            .or_else(|| self.questions.first())
    }

    /// The shown request's progress, made on first touch with one empty draft per question.
    fn progress_mut(&mut self) -> Option<&mut Progress> {
        let request = self.question()?;
        let (id, count) = (request.id.clone(), request.questions.len());
        let progress = self.progress.entry(id).or_default();
        progress.drafts.resize_with(count, Draft::default);
        progress.step = progress.step.min(count.saturating_sub(1));
        Some(progress)
    }

    /// Changes the draft of the step on show, unless its answer is on its way.
    fn redraft(&mut self, change: impl FnOnce(&mut Draft)) {
        if let Some(progress) = self.progress_mut().filter(|progress| !progress.locked()) {
            let step = progress.step;
            change(&mut progress.drafts[step]);
        }
    }

    /// The step on show, of how many, and its question.
    fn shown(&self) -> Option<(usize, usize, &Question)> {
        let request = self.question()?;
        let count = request.questions.len();
        let step = self.progress.get(&request.id).map_or(0, |progress| progress.step);
        let step = step.min(count.saturating_sub(1));
        Some((step, count, request.questions.get(step)?))
    }

    fn typed(&mut self, value: String) {
        let changed = self
            .progress_mut()
            .is_some_and(|progress| progress.draft().custom != value);
        if changed {
            self.redraft(|draft| draft.custom = value);
            self.choose_typed();
        }
    }

    /// Makes the typed answer, if there is one, the choice: the only one of a question with one answer.
    fn choose_typed(&mut self) {
        let multiple = self.shown().is_some_and(|(_, _, question)| question.multiple);
        self.redraft(|draft| {
            draft.custom_selected = !draft.custom.trim().is_empty();
            if draft.custom_selected && !multiple {
                draft.selected.clear();
            }
        });
    }

    /// Chooses the option at `index`; the only answer of a question goes straight on to the next question.
    fn choose(&mut self, index: usize) {
        let Some((step, count, question)) = self.shown() else {
            return;
        };
        let multiple = question.multiple;
        let Some(label) = question.options.get(index).map(|option| option.label.clone()) else {
            return;
        };
        if self.progress_mut().is_none_or(|progress| progress.locked()) {
            return;
        }
        self.redraft(|draft| pick(draft, &label, multiple));
        if !multiple && step + 1 < count {
            self.step_to(step + 1);
        }
    }

    fn step_to(&mut self, step: usize) {
        if let Some(progress) = self.progress_mut().filter(|progress| !progress.sending) {
            progress.step = step.min(progress.drafts.len().saturating_sub(1));
        }
    }

    /// The request next to the one on show, `offset` away, if there is one.
    fn neighbour(&self, offset: isize) -> Option<String> {
        let shown = self.question()?;
        let index = self.questions.iter().position(|request| request.id == shown.id)?;
        let next = index.checked_add_signed(offset)?;
        self.questions.get(next).map(|request| request.id.clone())
    }
}

impl Shell {
    /// Answers a permission; `instead` is what the model is told when it is refused.
    pub fn reply_permission(
        &mut self,
        request_id: String,
        reply: Reply,
        instead: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            if let Err(error) = client.reply_permission(&request_id, reply, instead).await {
                this.update(cx, |this, cx| this.fail(&error, cx)).ok();
            }
        })
        .detach();
    }

    /// Refuses the call on show, telling the model what was typed on its card.
    fn refuse(&mut self, reply: Reply, cx: &mut Context<Self>) {
        let Some(request) = self.attention.permissions.first() else {
            return;
        };
        let id = request.id.clone();
        let instead = self.attention.instead.read(cx).value().trim().to_string();
        self.reply_permission(id, reply, (!instead.is_empty()).then_some(instead), cx);
    }

    /// Takes a key pressed in an empty message box while a question is on show: a number chooses that
    /// answer, Enter sends what is chosen.
    pub fn answer_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let keys = &event.keystroke;
        if keys.modifiers.modified() || !self.composer.read(cx).value().is_empty() || !self.attachments.is_empty() {
            return false;
        }
        let open = self.open_session(cx);
        let waits = self.attention.question().is_some_and(|request| {
            let progress = self.attention.progress.get(&request.id);
            Some(&request.session_id) == open.as_ref() && progress.is_none_or(|progress| !progress.folded)
        });
        let Some((_, _, question)) = self.attention.shown().filter(|_| waits) else {
            return false;
        };
        if keys.key == "enter" {
            self.advance_question(cx);
            return true;
        }
        let (options, custom) = (question.options.len(), question.custom);
        match keys.key.parse::<usize>() {
            Ok(number) if (1..=options).contains(&number) => {
                self.attention.choose(number - 1);
                cx.notify();
            }
            Ok(number) if custom && number == options + 1 => {
                self.attention.custom.update(cx, |input, cx| input.focus(window, cx));
            }
            _ => return false,
        }
        true
    }

    /// Folds the shown question to its header, or opens it again; folded, it still waits.
    fn fold_question(&mut self, cx: &mut Context<Self>) {
        if let Some(progress) = self.attention.progress_mut() {
            progress.folded = !progress.folded;
        }
        cx.notify();
    }

    /// Goes on to the next question, or to one left unanswered, and sends the answers once all are made.
    fn advance_question(&mut self, cx: &mut Context<Self>) {
        let Some(progress) = self.attention.progress_mut() else {
            return;
        };
        if progress.sending || progress.folded {
            return;
        }
        if let Some(sent) = progress.sent.clone() {
            return self.answer_question(Some(sent), cx);
        }
        if progress.draft().answer().is_empty() {
            return;
        }
        let unanswered = progress.drafts.iter().position(|draft| draft.answer().is_empty());
        let next = match progress.step + 1 < progress.drafts.len() {
            true => Some(progress.step + 1),
            false => unanswered,
        };
        if let Some(next) = next {
            progress.step = next;
            return cx.notify();
        }
        let answers = progress.drafts.iter().map(Draft::answer).collect();
        self.answer_question(Some(answers), cx);
    }

    /// Sends the shown request's answers, or with `None` dismisses it unanswered.
    fn answer_question(&mut self, answers: Option<Vec<Vec<String>>>, cx: &mut Context<Self>) {
        let Some(request) = self.attention.question() else {
            return;
        };
        let (id, is_async) = (request.id.clone(), request.is_async);
        let Some(progress) = self.attention.progress_mut().filter(|progress| !progress.sending) else {
            return;
        };
        progress.sending = true;
        progress.failed = false;
        if is_async && progress.sent.is_none() {
            progress.sent.clone_from(&answers);
        }
        cx.notify();

        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            let sent = client.answer_question(&id, answers).await;
            this.update(cx, |this, cx| {
                // The engine's word that it was answered may have taken the card down already.
                if let Some(progress) = this.attention.progress.get_mut(&id) {
                    progress.sending = false;
                    progress.failed = sent.is_err();
                    progress.folded = false;
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
}

/// The cards over the composer: the oldest call asking leave, then the question on show.
pub fn render(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) -> Vec<AnyElement> {
    sync_custom(shell, window, cx);
    sync_instead(shell, window, cx);
    let open = shell.open_session(cx);
    let mut cards = Vec::new();
    if let Some(request) = shell.attention.permissions.first() {
        let thread = thread_link(shell, &request.session_id, open.as_deref(), cx);
        cards.push(permission::card(shell, request, thread, cx));
    }
    if let Some(request) = shell.attention.question() {
        let thread = thread_link(shell, &request.session_id, open.as_deref(), cx);
        cards.push(question::card(shell, request, thread, cx));
    }
    cards
}

/// Puts the typed answer of the step on show into the one input the card has.
fn sync_custom(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let shown = shell.attention.question().map(|request| request.id.clone());
    let now = shown.and_then(|id| {
        let progress = shell.attention.progress_mut()?;
        Some(((id, progress.step), progress.draft().custom))
    });
    let (place, text) = now.unzip();
    if shell.attention.custom_for != place {
        shell.attention.custom_for = place;
        let text = text.unwrap_or_default();
        shell
            .attention
            .custom
            .update(cx, |input, cx| input.set_value(text, window, cx));
    }
}

/// Empties what was typed for one permission before the next one shows.
fn sync_instead(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let shown = shell.attention.permissions.first().map(|request| request.id.clone());
    if shell.attention.instead_for != shown {
        shell.attention.instead_for = shown;
        shell
            .attention
            .instead
            .update(cx, |input, cx| input.set_value("", window, cx));
    }
}

/// "in <thread>", opening that conversation, for a request from one that is not on show.
fn thread_link(shell: &Shell, session_id: &str, open: Option<&str>, cx: &mut Context<Shell>) -> Option<AnyElement> {
    if open == Some(session_id) {
        return None;
    }
    let title = shell
        .session(session_id)
        .map(|session| session.title.clone())
        .filter(|title| !title.is_empty())
        .unwrap_or_else(|| t("drift.composer.anotherThread").to_string());
    let id = session_id.to_string();
    let link = div()
        .id(SharedString::from(format!("thread-{session_id}")))
        .min_w_0()
        .max_w(px(192.))
        .truncate()
        .text_size(text_px(12.))
        .text_color(color::ink_faint())
        .cursor_pointer()
        .hover(|link| link.text_color(color::ink()))
        .on_click(cx.listener(move |shell, _, window, cx| shell.open(Some(id.clone()), window, cx)))
        .child(t_with("drift.composer.pendingInThread", &[("thread", &title)]));

    Some(control::hinted(link, t("drift.composer.openThread")).into_any_element())
}

/// The kind of call a grant covers, and which ones.
pub fn grant_parts(grant: &Grant) -> (&str, String) {
    match grant {
        Grant::Exact { kind, target } => (kind, target.clone()),
        Grant::Subcommand { prefix } => {
            let what = t_with("drift.permissions.grant.subcommand", &[("prefix", prefix)]);
            ("bash", what)
        }
        Grant::Folder { kind, folder } => {
            let what = t_with("drift.permissions.grant.folder", &[("folder", folder)]);
            (kind, what)
        }
        Grant::Pattern(rule) => (&rule.kind, rule.pattern.clone()),
    }
}

/// Chooses `label`: the only choice of a question with one answer, one more or one fewer of a question with many.
fn pick(draft: &mut Draft, label: &str, multiple: bool) {
    if !multiple {
        draft.selected = vec![label.to_string()];
        draft.custom_selected = false;
    } else if draft.selected.iter().any(|chosen| chosen == label) {
        draft.selected.retain(|chosen| chosen != label);
    } else {
        draft.selected.push(label.to_string());
    }
}

/// One line of a card's list, which a click takes.
fn row(id: impl Into<SharedString>, chosen: bool) -> Stateful<Div> {
    div()
        .id(id.into())
        .flex()
        .items_start()
        .gap(px(10.))
        .w_full()
        .rounded(corner_px(8.))
        .border_1()
        .border_color(if chosen {
            color::edge_strong()
        } else {
            color::edge().opacity(0.)
        })
        .px(px(8.))
        .py(reach(5., 9.))
        .text_size(text_px(14.))
        .line_height(text_px(20.))
        .bg(if chosen {
            color::selected()
        } else {
            color::selected().opacity(0.)
        })
        .cursor_pointer()
        .hover(move |row| row.bg(color::hovered(chosen)))
}
