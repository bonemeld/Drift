//! What waits on the user, from every conversation: a call asking leave and a question asking an answer, as cards
//! over the composer.

use std::collections::HashMap;

use drift_types::event::Event;
use drift_types::permission::{Grant, Reason, Reply, Request as PermissionRequest};
use drift_types::question::{Question, Request as QuestionRequest};
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::{
    AnyElement, AppContext as _, Context, Div, Entity, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, Stateful, StatefulInteractiveElement as _, Styled as _, Subscription, Window,
    div, prelude::FluentBuilder as _, svg,
};

use crate::app::Shell;
use crate::design::control::{self, Tone};
use crate::design::{color, corner_px, icon_px, motion, px, text_px, type_};
use crate::diff;
use crate::dock::{TUCK, stacked};
use crate::i18n::{reword, t, t_with};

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
}

impl Attention {
    pub fn reword(&self, window: &mut Window, cx: &mut Context<Shell>) {
        reword(&self.custom, "drift.question.customPlaceholder", window, cx);
    }

    pub fn new(window: &mut Window, cx: &mut Context<Shell>) -> (Self, Subscription) {
        let custom = cx.new(|cx| InputState::new(window, cx).placeholder(t("drift.question.customPlaceholder")));
        let typing = cx.subscribe_in(&custom, window, |shell, input, event: &InputEvent, _, cx| match event {
            InputEvent::Change => {
                let value = input.read(cx).value().to_string();
                shell.attention.typed(value);
                cx.notify();
            }
            InputEvent::PressEnter { shift: false, .. } => shell.advance_question(cx),
            _ => {}
        });
        let attention = Self {
            permissions: Vec::new(),
            questions: Vec::new(),
            focused: None,
            progress: HashMap::new(),
            custom,
            custom_for: None,
        };

        (attention, typing)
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
        } else if matches!(what, "question" | "async") {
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
            self.questions =
                serde_json::from_value(json!([request, with(json!({ "id": "staged-2", "questions": [] }))]))
                    .expect("staged questions");
            self.redraft(|draft| draft.selected = vec!["WebSocket (Recommended)".into()]);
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

    fn typed(&mut self, value: String) {
        self.redraft(|draft| {
            if draft.custom != value {
                draft.custom = value;
                draft.custom_selected = true;
            }
        });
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
    pub fn reply_permission(&mut self, request_id: String, reply: Reply, cx: &mut Context<Self>) {
        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            if let Err(error) = client.reply_permission(&request_id, reply).await {
                this.update(cx, |this, cx| this.fail(&error, cx)).ok();
            }
        })
        .detach();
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
    let open = shell.open_session(cx);
    let mut cards = Vec::new();
    if let Some(request) = shell.attention.permissions.first() {
        let thread = thread_link(shell, &request.session_id, open.as_deref(), cx);
        cards.push(permission_card(request, thread, shell.prefs.cards.separate, cx));
    }
    if let Some(request) = shell.attention.question() {
        let thread = thread_link(shell, &request.session_id, open.as_deref(), cx);
        cards.push(question_card(shell, request, thread, cx));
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

fn grant_label(grant: &Grant) -> String {
    let (kind, what) = grant_parts(grant);
    format!("{kind}: {what}")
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

/// Why the engine asks about a shell line no rule decided.
fn reason(reason: Reason) -> &'static str {
    t(match reason {
        Reason::Outside => "drift.permission.reason.outside",
        Reason::Unresolved => "drift.permission.reason.unresolved",
        Reason::Secret => "drift.permission.reason.secret",
        Reason::Searches => "drift.permission.reason.searches",
        Reason::BeyondUndo => "drift.permission.reason.beyondUndo",
        Reason::Moves => "drift.permission.reason.moves",
        Reason::Hidden => "drift.permission.reason.hidden",
    })
}

fn permission_card(
    request: &PermissionRequest,
    thread: Option<AnyElement>,
    separate: bool,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let ask = &request.ask;
    // A call with no description of its own is titled with its target; that is shown once, below.
    let title = (ask.title != ask.pattern).then(|| ask.title.clone());
    let covers = (!request.always.is_empty()).then(|| {
        let what = request.always.iter().map(grant_label).collect::<Vec<_>>().join("; ");
        t_with("drift.permission.alwaysCovers", &[("what", &what)])
    });
    let reply = |name: &'static str, label: &'static str, tone: Tone, reply: Reply, cx: &mut Context<Shell>| {
        let id = request.id.clone();
        control::button(name, label, tone)
            .on_click(cx.listener(move |shell, _, _, cx| shell.reply_permission(id.clone(), reply.clone(), cx)))
    };
    let always = reply(
        "permit-always",
        t("drift.permission.always"),
        Tone::Plain,
        Reply::Always,
        cx,
    );
    let stop = reply("permit-stop", t("drift.permission.stop"), Tone::Danger, Reply::Stop, cx);

    let header = div()
        .flex()
        .items_start()
        .justify_between()
        .gap(px(12.))
        .mb(px(8.))
        .child(
            div()
                .flex()
                .flex_wrap()
                .min_w_0()
                .gap(px(6.))
                .text_size(text_px(14.))
                .child(
                    div()
                        .text_color(color::warn())
                        .child(t("notification.permission.title")),
                )
                .children(title.map(|title| div().min_w_0().text_color(color::ink()).child(title))),
        )
        .children(thread);
    let target = (!ask.pattern.is_empty()).then(|| {
        div()
            .id("permit-target")
            .mb(px(8.))
            .max_h(px(128.))
            .overflow_y_scroll()
            .rounded(corner_px(4.))
            .bg(color::raised())
            .px(px(8.))
            .py(px(4.))
            .font_family(type_::code_font())
            .text_size(text_px(12.))
            .text_color(color::ink_muted())
            .child(ask.pattern.clone())
    });
    let why = ask.reason.map(|why| {
        div()
            .mb(px(8.))
            .text_size(text_px(12.))
            .text_color(color::ink_faint())
            .child(reason(why))
    });
    let change = ask
        .diff
        .as_deref()
        .filter(|change| !change.is_empty())
        .map(|change| div().mb(px(8.)).child(diff::unified("permit-diff", "", change, 320.)));

    let card = div()
        .w_full()
        .max_w(px(crate::transcript::COLUMN))
        .rounded(corner_px(12.))
        .border_1()
        .border_color(color::warn().opacity(0.4))
        .bg(color::surface())
        .shadow_lg()
        .px(px(12.))
        .py(px(10.))
        .map(|card| stacked(card, separate).pb(px(if separate { 10. } else { 10. + TUCK })))
        .child(header)
        .children(target)
        .children(why)
        .children(change)
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(8.))
                .child(reply(
                    "permit-once",
                    t("settings.permissions.action.allow"),
                    Tone::Plain,
                    Reply::Once,
                    cx,
                ))
                .child(match covers {
                    Some(covers) => control::hinted(always, covers),
                    None => always,
                })
                .child(reply(
                    "permit-deny",
                    t("settings.permissions.action.deny"),
                    Tone::Danger,
                    Reply::Deny,
                    cx,
                ))
                .child(control::hinted(stop, t("drift.permission.stopHint"))),
        );

    motion::fade_in(
        card,
        SharedString::from(format!("permit-{}", request.id)),
        motion::ENTER,
    )
    .into_any_element()
}

fn question_card(
    shell: &Shell,
    request: &QuestionRequest,
    thread: Option<AnyElement>,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let blank = Progress::default();
    let progress = shell.attention.progress.get(&request.id).unwrap_or(&blank);
    let step = progress.step.min(request.questions.len().saturating_sub(1));
    let Some(question) = request.questions.get(step) else {
        return div().into_any_element();
    };
    let draft = progress.draft();

    let card = stacked(div(), shell.prefs.cards.separate)
        .w_full()
        .max_w(px(crate::transcript::COLUMN))
        .rounded(corner_px(12.))
        .border_1()
        .border_color(color::edge_strong())
        .bg(color::surface())
        .shadow_lg()
        .overflow_hidden()
        .children(stack_strip(shell, cx))
        .child(question_header(request, progress, step, thread, cx))
        .when(!progress.folded, |card| {
            card.child(question_body(shell, question, &draft, progress.locked(), cx))
                .children(delivery_note(progress))
                .child(question_footer(request, progress, step, !draft.answer().is_empty(), cx))
        });

    motion::fade_in(card, SharedString::from(format!("ask-{}", request.id)), motion::ENTER).into_any_element()
}

/// Steps through the waiting requests when there is more than one.
fn stack_strip(shell: &Shell, cx: &mut Context<Shell>) -> Option<AnyElement> {
    let attention = &shell.attention;
    let total = attention.questions.len();
    if total < 2 {
        return None;
    }
    let shown = attention.question()?;
    let position = attention.questions.iter().position(|request| request.id == shown.id)? + 1;
    let step = |name: &'static str, icon: &'static str, hint: &'static str, target: Option<String>| {
        let button = div()
            .id(name)
            .flex()
            .flex_shrink_0()
            .items_center()
            .justify_center()
            .size(px(24.))
            .rounded(corner_px(4.))
            .child(svg().path(icon).size(icon_px(14.)).text_color(color::ink_muted()));
        let Some(target) = target else {
            return button.opacity(0.3);
        };
        control::hinted(button, t(hint))
            .cursor_pointer()
            .hover(|button| button.bg(color::raised()))
            .on_click(cx.listener(move |shell, _, _, cx| {
                shell.attention.focused = Some(target.clone());
                cx.notify();
            }))
    };
    let previous = step(
        "ask-previous",
        "icons/chevron-left.svg",
        "drift.question.stack.previous",
        attention.neighbour(-1),
    );
    let next = step(
        "ask-next",
        "icons/chevron-right.svg",
        "drift.question.stack.next",
        attention.neighbour(1),
    );
    let place = t_with(
        "drift.question.stack.position",
        &[("current", &position.to_string()), ("total", &total.to_string())],
    );
    let picker = stack_picker(shell, &shown.id, cx);

    Some(
        div()
            .flex()
            .items_center()
            .gap(px(4.))
            .px(px(8.))
            .py(px(4.))
            .border_b_1()
            .border_color(color::edge())
            .bg(color::raised().opacity(0.4))
            .child(previous)
            .child(
                div()
                    .px(px(4.))
                    .text_size(text_px(12.))
                    .text_color(color::ink_muted())
                    .child(place),
            )
            .child(next)
            .child(div().ml_auto().min_w_0().child(picker))
            .into_any_element(),
    )
}

/// The waiting requests, each by what it asks and the thread it came from, any of which can come forward.
fn stack_picker(shell: &Shell, shown: &str, cx: &mut Context<Shell>) -> AnyElement {
    let items: Vec<(String, String, String)> = shell
        .attention
        .questions
        .iter()
        .map(|request| {
            let title = request
                .questions
                .first()
                .map(|question| question.header.clone())
                .filter(|header| !header.is_empty())
                .unwrap_or_else(|| t_with("drift.question.number", &[("number", "1")]));
            let thread = shell
                .session(&request.session_id)
                .map(|session| session.title.clone())
                .filter(|title| !title.is_empty())
                .unwrap_or_else(|| t("drift.composer.anotherThread").to_string());
            let detail = match request.is_async {
                true => thread,
                false => format!("{} · {thread}", t("drift.question.blocking")),
            };
            (request.id.clone(), title, detail)
        })
        .collect();
    let current = items
        .iter()
        .find(|(id, ..)| id == shown)
        .map(|(_, title, _)| title.clone())
        .unwrap_or_default();
    let (shell, shown) = (cx.entity().downgrade(), shown.to_string());
    Button::new("ask-pick")
        .ghost()
        .xsmall()
        .label(current)
        .dropdown_caret(true)
        .tooltip(t("drift.question.stack.pick"))
        .dropdown_menu_with_anchor(gpui_kit::Anchor::TopRight, move |menu, _, _| {
            let menu = menu.min_w(px(352.)).max_w(px(352.)).scrollable(true);
            items.iter().fold(menu, |menu, (id, title, detail)| {
                let (title, detail) = (title.clone(), detail.clone());
                let (shell, id) = (shell.clone(), id.clone());
                let item = PopupMenuItem::element(move |_, _| {
                    div()
                        .flex()
                        .flex_col()
                        .min_w_0()
                        .child(div().truncate().child(title.clone()))
                        .child(
                            div()
                                .truncate()
                                .text_size(text_px(12.))
                                .text_color(color::ink_faint())
                                .child(detail.clone()),
                        )
                })
                .checked(id == shown)
                .on_click(move |_, _, cx| {
                    shell
                        .update(cx, |shell, cx| {
                            shell.attention.focused = Some(id.clone());
                            cx.notify();
                        })
                        .ok();
                });
                menu.item(item)
            })
        })
        .into_any_element()
}

fn question_header(
    request: &QuestionRequest,
    progress: &Progress,
    step: usize,
    thread: Option<AnyElement>,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let question = &request.questions[step];
    let count = request.questions.len();
    let folded = progress.folded;
    let counted = (count > 1).then(|| {
        let of = t_with(
            "session.question.progress",
            &[("current", &(step + 1).to_string()), ("total", &count.to_string())],
        );
        div().flex_shrink_0().text_color(color::ink_muted()).child(of)
    });
    let chevron = match folded {
        true => "icons/chevron-right.svg",
        false => "icons/chevron-down.svg",
    };
    let title = div()
        .id("ask-fold")
        .flex()
        .items_center()
        .min_w_0()
        .gap(px(6.))
        .cursor_pointer()
        .text_color(color::accent())
        .on_click(cx.listener(|shell, _, _, cx| shell.fold_question(cx)))
        .child(div().min_w_0().truncate().child(question.header.clone()))
        .child(svg().path(chevron).size(icon_px(12.)).text_color(color::accent()));
    let hint = match folded {
        true => "drift.question.expand",
        false => "drift.question.collapse",
    };

    let later = request.is_async.then(|| {
        let label = match folded {
            true => "drift.question.answerNow",
            false => "drift.question.answerLater",
        };
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .mt(px(8.))
            .text_size(text_px(12.))
            .child(
                div()
                    .text_color(color::ink_faint())
                    .child(t("drift.question.asyncHint")),
            )
            .child(
                div()
                    .id("ask-later")
                    .flex_shrink_0()
                    .rounded(corner_px(4.))
                    .px(px(4.))
                    .py(px(2.))
                    .cursor_pointer()
                    .text_color(color::accent())
                    .hover(|button| button.bg(color::accent().opacity(0.1)))
                    .on_click(cx.listener(|shell, _, _, cx| shell.fold_question(cx)))
                    .child(t(label)),
            )
    });
    let summary = folded.then(|| {
        div()
            .mt(px(6.))
            .truncate()
            .text_size(text_px(14.))
            .text_color(color::ink_muted())
            .child(question.question.clone())
    });
    let dots = (!folded && count > 1).then(|| step_dots(progress, step, count, cx));

    div()
        .px(px(16.))
        .py(px(14.))
        .border_b_1()
        .border_color(color::edge())
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(12.))
                .text_size(text_px(12.))
                .font_weight(FontWeight::MEDIUM)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .min_w_0()
                        .gap(px(8.))
                        .children(counted)
                        .children(thread),
                )
                .child(control::hinted(title, t(hint))),
        )
        .children(summary)
        .children(later)
        .children(dots)
        .into_any_element()
}

/// One bar per question: the one on show, those answered, those still to answer.
fn step_dots(progress: &Progress, step: usize, count: usize, cx: &mut Context<Shell>) -> AnyElement {
    let bars = (0..count).map(|index| {
        let answered = progress
            .drafts
            .get(index)
            .is_some_and(|draft| !draft.answer().is_empty());
        let fill = match (index == step, answered) {
            (true, _) => color::accent(),
            (false, true) => color::accent().opacity(0.35),
            (false, false) => color::edge(),
        };
        let bar = div()
            .id(SharedString::from(format!("ask-step-{index}")))
            .flex_1()
            .h(px(4.))
            .rounded_full()
            .bg(fill)
            .cursor_pointer()
            .on_click(cx.listener(move |shell, _, _, cx| {
                shell.attention.step_to(index);
                cx.notify();
            }));
        let number = (index + 1).to_string();
        control::hinted(bar, t_with("drift.question.number", &[("number", &number)]))
    });

    div().flex().gap(px(6.)).mt(px(12.)).children(bars).into_any_element()
}

fn question_body(
    shell: &Shell,
    question: &Question,
    draft: &Draft,
    locked: bool,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let multiple = question.multiple;
    let options = question.options.iter().enumerate().map(|(index, option)| {
        let label = option.label.clone();
        let selected = draft.selected.contains(&label);
        let described = (!option.description.is_empty()).then(|| {
            div()
                .mt(px(2.))
                .text_size(text_px(12.))
                .line_height(text_px(19.5))
                .text_color(color::ink_muted())
                .child(option.description.clone())
        });
        choice_row(SharedString::from(format!("ask-option-{index}")), selected, multiple)
            .when(!locked, |row| {
                row.on_click(cx.listener(move |shell, _, _, cx| {
                    shell.attention.redraft(|draft| pick(draft, &label, multiple));
                    cx.notify();
                }))
            })
            .child(
                div()
                    .min_w_0()
                    .child(
                        div()
                            .text_size(text_px(14.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(color::ink())
                            .child(option.label.clone()),
                    )
                    .children(described),
            )
    });
    let custom = question.custom.then(|| {
        let input = shell.attention.custom.clone();
        let typing = match draft.custom_selected {
            true => div()
                .mt(px(8.))
                .text_size(text_px(14.))
                .child(Input::new(&input).disabled(locked))
                .into_any_element(),
            false => div()
                .mt(px(2.))
                .text_size(text_px(12.))
                .text_color(color::ink_muted())
                .child(t("drift.question.customHint"))
                .into_any_element(),
        };
        choice_row("ask-custom", draft.custom_selected, multiple)
            .when(!locked && !draft.custom_selected, |row| {
                row.on_click(cx.listener(move |shell, _, window, cx| {
                    shell.attention.redraft(|draft| {
                        if !multiple {
                            draft.selected.clear();
                        }
                        draft.custom_selected = true;
                    });
                    input.update(cx, |input, cx| input.focus(window, cx));
                    cx.notify();
                }))
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .text_size(text_px(14.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(color::ink())
                            .child(t("drift.question.custom")),
                    )
                    .child(typing),
            )
    });
    let hint = match multiple {
        true => "drift.question.selectMultiple",
        false => "drift.question.selectOne",
    };

    div()
        .px(px(16.))
        .pt(px(14.))
        .pb(px(16.))
        .child(
            div()
                .text_size(text_px(14.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(color::ink())
                .child(question.question.clone()),
        )
        .child(
            div()
                .mt(px(4.))
                .text_size(text_px(12.))
                .text_color(color::ink_faint())
                .child(t(hint)),
        )
        .child(
            div()
                .id("ask-options")
                .flex()
                .flex_col()
                .gap(px(8.))
                .mt(px(12.))
                .max_h(shell.room.left(px(AROUND), px(96.), px(416.)))
                .overflow_y_scroll()
                .children(options)
                .children(custom),
        )
        .into_any_element()
}

/// The height of everything on screen with a question's choices: the header, the composer and the card's own rows.
const AROUND: f32 = 360.;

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

/// One choice's row with its mark: a box when several may be chosen, a ring when one.
fn choice_row(id: impl Into<SharedString>, checked: bool, multiple: bool) -> Stateful<Div> {
    let inside = match (checked, multiple) {
        (false, _) => None,
        (true, true) => Some(
            svg()
                .path("icons/check.svg")
                .size(icon_px(12.))
                .text_color(color::accent_ink())
                .into_any_element(),
        ),
        (true, false) => Some(
            div()
                .size(px(6.))
                .rounded_full()
                .bg(color::accent_ink())
                .into_any_element(),
        ),
    };
    let mark = div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .size(px(16.))
        .mt(px(2.))
        .border_1()
        .map(|mark| match multiple {
            true => mark.rounded(corner_px(4.)),
            false => mark.rounded_full(),
        })
        .map(|mark| match checked {
            true => mark.border_color(color::accent()).bg(color::accent()),
            false => mark.border_color(color::edge_strong()).bg(color::surface()),
        })
        .children(inside);

    div()
        .id(id.into())
        .flex()
        .items_start()
        .gap(px(12.))
        .w_full()
        .rounded(corner_px(8.))
        .border_1()
        .px(px(14.))
        .py(px(12.))
        .cursor_pointer()
        .map(|row| match checked {
            true => row
                .border_color(color::accent().opacity(0.7))
                .bg(color::accent().opacity(0.08)),
            false => row
                .border_color(color::edge())
                .bg(color::raised().opacity(0.3))
                .hover(|row| row.border_color(color::edge_strong()).bg(color::raised().opacity(0.6))),
        })
        .child(mark)
}

/// What became of an answer that could not be confirmed sent.
fn delivery_note(progress: &Progress) -> Option<AnyElement> {
    let (key, ink) = match (progress.sent.is_some(), progress.failed) {
        (true, _) => ("session.question.deliveryUnconfirmed", color::ink_muted()),
        (false, true) => ("drift.question.sendFailed", color::danger()),
        (false, false) => return None,
    };
    Some(
        div()
            .px(px(16.))
            .pb(px(12.))
            .text_size(text_px(12.))
            .text_color(ink)
            .child(t(key))
            .into_any_element(),
    )
}

fn question_footer(
    request: &QuestionRequest,
    progress: &Progress,
    step: usize,
    answered: bool,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let retrying = progress.sent.is_some();
    let label = match (progress.sending, retrying, step + 1 < request.questions.len()) {
        (true, _, _) => "drift.question.sending",
        (false, true, _) => "session.question.retryOriginal",
        (false, false, true) => "dialog.releaseNotes.action.next",
        (false, false, false) => "common.submit",
    };
    let ready = !progress.sending && (retrying || answered);
    let submit = control::button("ask-submit", t(label), Tone::Primary).map(|button| match ready {
        true => button.on_click(cx.listener(|shell, _, _, cx| shell.advance_question(cx))),
        false => button.opacity(0.5),
    });
    let back = (step > 0).then(|| {
        control::button("ask-back", t("common.goBack"), Tone::Plain).on_click(cx.listener(move |shell, _, _, cx| {
            shell.attention.step_to(step - 1);
            cx.notify();
        }))
    });
    let dismiss = control::button("ask-dismiss", t("common.dismiss"), Tone::Danger)
        .on_click(cx.listener(|shell, _, _, cx| shell.answer_question(None, cx)));

    div()
        .flex()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap(px(8.))
        .px(px(16.))
        .py(px(12.))
        .border_t_1()
        .border_color(color::edge())
        .bg(color::raised().opacity(0.2))
        .child(dismiss)
        .child(div().flex().flex_wrap().gap(px(8.)).children(back).child(submit))
        .into_any_element()
}
