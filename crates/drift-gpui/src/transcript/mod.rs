//! The open conversation: its messages kept in step with the engine's events, drawn in a virtual list.

mod body;
mod groups;
mod message;
mod tool;

use std::collections::{HashMap, HashSet};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use drift_engine::event::Event;
use drift_engine::session::types::{MessageWithParts, Part, PartRow, Role};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::message_scroller::{MessageScroller, MessageScrollerState};
use gpui_kit::component::text::TextViewStyle;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, HighlightStyle, IntoElement, ParentElement as _, Render,
    StyleRefinement, Styled as _, Task, Window, div, px,
};

use crate::design::color;
use crate::engine::Client;
use groups::{At, Group};

/// The transcript's column, as Drift's `max-w-3xl`.
pub const COLUMN: f32 = 768.;

/// How many of a conversation's newest messages open with it; the most one request returns.
const PAGE: usize = 200;

pub struct Transcript {
    client: Client,
    session_id: Option<String>,
    messages: Vec<MessageWithParts>,
    /// Whether the conversation may hold messages older than the first one here.
    earlier: bool,
    /// A page of older messages is being read.
    reading_earlier: bool,
    /// The message, counted from the first, to show once every page is read.
    seek: Option<usize>,
    scroller: Entity<MessageScrollerState>,
    running: bool,
    /// Markdown as Drift draws it, with the dark code theme the kit picked.
    style: TextViewStyle,
    /// How each message's parts fold into rows, one list per message.
    groups: Vec<Vec<Group>>,
    /// Rows the user opened or closed, by part or group key; the rest open as their kind does.
    opened: HashMap<String, bool>,
    /// Calls waiting for the user's leave.
    waiting: HashSet<String>,
    /// The message that shows the turn is thinking, while it runs.
    thinking_at: Option<usize>,
    /// `--stage open`: every row opens, so their bodies can be looked at.
    #[cfg(feature = "snapshot")]
    pub open_all: bool,
    /// Redraws once a second while the conversation runs, so the time each call has taken goes on counting.
    ticker: Option<Task<()>>,
}

/// What every row of one frame draws from.
pub struct Scene<'a> {
    transcript: &'a Transcript,
    entity: Entity<Transcript>,
    /// Milliseconds since 1970, as the engine stamps its times.
    now: i64,
}

impl Transcript {
    pub fn new(client: Client, cx: &mut Context<Self>) -> Self {
        Self {
            client,
            session_id: None,
            messages: Vec::new(),
            earlier: false,
            reading_earlier: false,
            seek: None,
            scroller: cx.new(|cx| MessageScrollerState::new(0, cx)),
            running: false,
            style: TextViewStyle {
                inline_code: HighlightStyle {
                    color: Some(color::accent()),
                    ..Default::default()
                },
                is_dark: true,
                paragraph_gap: gpui_kit::rems(0.7),
                highlight_theme: cx.theme().highlight_theme.clone(),
                ..Default::default()
            },
            groups: Vec::new(),
            opened: HashMap::new(),
            waiting: HashSet::new(),
            thinking_at: None,
            #[cfg(feature = "snapshot")]
            open_all: false,
            ticker: None,
        }
    }

    pub fn session_id(&self) -> Option<&str> {
        self.session_id.as_deref()
    }

    /// Shows `session_id`; a newer open wins over a slower older one.
    pub fn open(&mut self, session_id: Option<String>, cx: &mut Context<Self>) {
        self.session_id = session_id.clone();
        self.messages.clear();
        self.groups.clear();
        self.opened.clear();
        self.thinking_at = None;
        self.earlier = false;
        self.reading_earlier = false;
        self.set_running(false, cx);
        self.scroller.update(cx, |scroller, cx| scroller.reset(0, cx));
        cx.notify();
        let Some(id) = session_id else {
            return;
        };

        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            let messages = client.messages(&id, None, PAGE).await.unwrap_or_default();
            this.update(cx, |this, cx| {
                if this.session_id.as_deref() != Some(id.as_str()) {
                    return;
                }
                let count = messages.len();
                this.earlier = count == PAGE;
                this.messages = messages;
                this.regroup_all();
                this.thinking_at = this.thinking().map(|(at, _)| at);
                this.scroller.update(cx, |scroller, cx| scroller.reset(count, cx));
                match this.seek {
                    Some(_) => this.go_on_seeking(cx),
                    None => this.scroller.update(cx, |scroller, cx| scroller.scroll_to_end(cx)),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Reads the page before the oldest message here and puts it above, the view staying where it is. The list
    /// asks as it draws its first row, so scrolling up through a long conversation never reaches an end early.
    fn read_earlier(&mut self, cx: &mut Context<Self>) {
        if !self.earlier || self.reading_earlier {
            return;
        }
        let (Some(session), Some(first)) = (self.session_id.clone(), self.messages.first()) else {
            return;
        };
        let first = first.info.id.clone();
        self.reading_earlier = true;

        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            let page = client.messages(&session, Some(&first), PAGE).await;
            this.update(cx, |this, cx| {
                let still = this.session_id.as_deref() == Some(session.as_str())
                    && this.messages.first().is_some_and(|message| message.info.id == first);
                if !still {
                    return;
                }
                this.reading_earlier = false;
                // A page that cannot be read ends the paging rather than asking again on every frame.
                let page = page.unwrap_or_default();
                this.earlier = page.len() == PAGE;
                let count = page.len();
                this.messages.splice(0..0, page);
                this.regroup_all();
                this.thinking_at = this.thinking().map(|(at, _)| at);
                this.scroller.update(cx, |scroller, cx| scroller.prepend(count, cx));
                this.go_on_seeking(cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Goes to message `at`, counted from the conversation's first, reading every older page on the way.
    pub fn seek(&mut self, at: usize, cx: &mut Context<Self>) {
        self.seek = Some(at);
        self.go_on_seeking(cx);
        cx.notify();
    }

    /// Up to the oldest message while there are older pages, which reads the next; then to the one sought.
    fn go_on_seeking(&mut self, cx: &mut Context<Self>) {
        let Some(at) = self.seek else {
            return;
        };
        let target = match self.earlier {
            true => 0,
            false => at.min(self.messages.len().saturating_sub(1)),
        };
        self.scroller.update(cx, |scroller, cx| {
            scroller.scroll_to_item(target, cx);
        });
    }

    pub fn set_running(&mut self, running: bool, cx: &mut Context<Self>) {
        if self.running == running {
            return;
        }
        self.running = running;
        self.ticker = running.then(|| {
            cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(Duration::from_secs(1)).await;
                    if this.update(cx, |_, cx| cx.notify()).is_err() {
                        break;
                    }
                }
            })
        });
        self.rethink(cx);
        cx.notify();
    }

    /// The calls waiting for the user's leave, from every conversation; those here say so on their rows.
    pub fn set_waiting(&mut self, calls: HashSet<String>, cx: &mut Context<Self>) {
        if self.waiting == calls {
            return;
        }
        let changed: HashSet<&String> = self.waiting.symmetric_difference(&calls).collect();
        let touched: Vec<usize> = (0..self.messages.len())
            .filter(|index| {
                self.messages[*index].parts.iter().any(|row| match &row.part {
                    Part::ToolCall { call_id, .. } => changed.contains(call_id),
                    _ => false,
                })
            })
            .collect();
        self.waiting = calls;
        for index in touched {
            self.remeasure_flow(index, cx);
        }
        self.rethink(cx);
        cx.notify();
    }

    fn awaits(&self, part: &Part) -> bool {
        matches!(part, Part::ToolCall { call_id, .. } if self.waiting.contains(call_id))
    }

    fn part(&self, at: At) -> Option<&PartRow> {
        self.messages.get(at.message)?.parts.get(at.part)
    }

    fn opened(&self, key: &str) -> Option<bool> {
        #[cfg(feature = "snapshot")]
        if self.open_all {
            return Some(true);
        }
        self.opened.get(key).copied()
    }

    /// Opens a row the user clicked, or closes it; `message` is one the row's flow holds.
    fn toggle(&mut self, key: &str, was_open: bool, message: usize, cx: &mut Context<Self>) {
        self.opened.insert(key.to_string(), !was_open);
        self.remeasure_flow(message, cx);
        cx.notify();
    }

    /// The message to show the turn thinking under, and the heading of what it reasons about: the reply being
    /// written, or a prompt no reply has answered yet.
    fn thinking(&self) -> Option<(usize, Option<String>)> {
        if !self.running {
            return None;
        }
        let unfinished = self
            .messages
            .iter()
            .rposition(|message| message.info.role == Role::Assistant && message.info.finished_at.is_none());
        let anchor = unfinished.or_else(|| self.messages.len().checked_sub(1))?;
        let message = &self.messages[anchor];
        // After a failure the turn is over, unless another attempt is already under way.
        let failed = message::problem(&message.info).is_some_and(|problem| !problem.interrupted);
        if (unfinished.is_none() && failed) || message.parts.iter().any(|row| self.awaits(&row.part)) {
            return None;
        }
        let heading = message.parts.iter().rev().find_map(|row| match &row.part {
            Part::Reasoning { text, .. } => message::reasoning_heading(text),
            _ => None,
        });
        Some((anchor, heading))
    }

    /// Moves the thinking line to the message that should show it now.
    fn rethink(&mut self, cx: &mut Context<Self>) {
        let now = self.thinking().map(|(at, _)| at);
        if now != self.thinking_at {
            for index in [self.thinking_at, now].into_iter().flatten() {
                self.remeasure(index, cx);
            }
            self.thinking_at = now;
        }
    }

    fn regroup_all(&mut self) {
        self.groups = groups::group(&self.messages, 0, self.messages.len());
    }

    /// Folds the flow of replies around `index` again, and remeasures the rows whose groups changed.
    fn regroup(&mut self, index: usize, cx: &mut Context<Self>) {
        let (from, to) = groups::flow_around(&self.messages, index);
        let fresh = groups::group(&self.messages, from, to);
        let changed: Vec<usize> = (from..to)
            .filter(|at| self.groups.get(*at) != fresh.get(at - from))
            .collect();
        self.groups.splice(from..to.min(self.groups.len()), fresh);
        for at in changed.into_iter().chain([index]) {
            self.remeasure(at, cx);
        }
    }

    /// Takes in an event for the open conversation; others are not its business.
    pub fn apply(&mut self, event: &Event, cx: &mut Context<Self>) {
        let Some(open) = self.session_id.clone() else {
            return;
        };
        match event {
            Event::MessageCreated { message } if message.session_id == open => {
                self.messages.push(MessageWithParts {
                    info: message.clone(),
                    parts: Vec::new(),
                });
                self.groups.push(Vec::new());
                self.scroller.update(cx, |scroller, cx| {
                    scroller.append(1, cx);
                });
                self.regroup(self.messages.len() - 1, cx);
            }
            Event::MessageUpdated { message } if message.session_id == open => {
                if let Some(index) = self.index(&message.id) {
                    self.messages[index].info = message.clone();
                    self.regroup(index, cx);
                }
            }
            Event::MessageRemoved { session_id, message_id } if *session_id == open => {
                if let Some(index) = self.index(message_id) {
                    self.messages.remove(index);
                    self.regroup_all();
                    self.thinking_at = None;
                    self.scroller.update(cx, |scroller, cx| {
                        scroller.splice(index..index + 1, 0, cx);
                    });
                }
            }
            Event::PartCreated { part } | Event::PartUpdated { part } if part.session_id == open => {
                self.put(part.clone(), cx);
            }
            Event::PartDelta {
                session_id,
                message_id,
                part_id,
                delta,
                offset,
            } if *session_id == open => self.append((message_id, part_id), delta, *offset, cx),
            _ => return,
        }
        self.rethink(cx);
        cx.notify();
    }

    fn index(&self, message_id: &str) -> Option<usize> {
        self.messages.iter().rposition(|message| message.info.id == message_id)
    }

    fn remeasure(&self, index: usize, cx: &mut Context<Self>) {
        self.scroller.update(cx, |scroller, cx| {
            scroller.remeasure_items(index..index + 1, cx);
        });
    }

    /// Remeasures every row of the flow `index` is in: a group draws in its first message's row, whatever
    /// message the part that changed is in.
    fn remeasure_flow(&self, index: usize, cx: &mut Context<Self>) {
        let (from, to) = groups::flow_around(&self.messages, index);
        self.scroller.update(cx, |scroller, cx| {
            scroller.remeasure_items(from..to, cx);
        });
    }

    fn put(&mut self, part: PartRow, cx: &mut Context<Self>) {
        let Some(index) = self.index(&part.message_id) else {
            return;
        };
        let parts = &mut self.messages[index].parts;
        match parts.iter_mut().find(|row| row.id == part.id) {
            Some(row) => *row = part,
            None => parts.push(part),
        }
        self.regroup(index, cx);
        self.remeasure_flow(index, cx);
    }

    /// Streamed text at `offset` UTF-16 units; what the part already holds is not added twice.
    fn append(&mut self, (message_id, part_id): (&str, &str), delta: &str, offset: usize, cx: &mut Context<Self>) {
        let Some(index) = self.index(message_id) else {
            return;
        };
        let Some(row) = self.messages[index].parts.iter_mut().find(|row| row.id == part_id) else {
            return;
        };
        let mut first_words = false;
        if let Part::Text { text } | Part::Reasoning { text, .. } = &mut row.part {
            first_words = text.trim().is_empty();
            let held = text.encode_utf16().count();
            if offset >= held {
                text.push_str(delta);
            } else {
                let skip = held - offset;
                let rest: String = String::from_utf16_lossy(&delta.encode_utf16().skip(skip).collect::<Vec<_>>());
                text.push_str(&rest);
            }
        }
        // Text that starts to show ends any run of calls before it.
        match first_words {
            true => self.regroup(index, cx),
            false => self.remeasure(index, cx),
        }
    }

    fn render_message(&self, entity: Entity<Self>, index: usize, now: i64) -> AnyElement {
        let Some(message) = self.messages.get(index) else {
            return div().into_any_element();
        };
        let thinking = self
            .thinking()
            .filter(|(at, _)| *at == index)
            .map(|(_, heading)| heading);
        let scene = Scene {
            transcript: self,
            entity,
            now,
        };
        let body = match message.info.role {
            Role::User => message::user(message, thinking),
            Role::Assistant => {
                let groups = self.groups.get(index).map_or(&[][..], Vec::as_slice);
                message::assistant(&scene, index, groups, thinking)
            }
        };
        div()
            .w_full()
            .flex()
            .justify_center()
            .px(px(16.))
            .child(div().w_full().max_w(px(COLUMN)).child(body))
            .into_any_element()
    }
}

impl Render for Transcript {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        let more = self.earlier && !self.reading_earlier;
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.as_millis() as i64);
        let rows = MessageScroller::new("transcript", self.scroller.clone(), move |index, _, cx: &mut App| {
            if index == 0 && more {
                let this = this.clone();
                cx.defer(move |cx| this.update(cx, Self::read_earlier));
            }
            this.read(cx).render_message(this.clone(), index, now)
        })
        .with_bottom_fade(color::bg())
        .with_row_style(StyleRefinement::default().pb(px(0.)))
        .with_content_style(StyleRefinement::default().pt(px(20.)).pb(px(24.)));

        div().size_full().min_h_0().child(rows)
    }
}
