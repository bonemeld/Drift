//! The open conversation: its messages kept in step with the engine's events, drawn in a virtual list.

mod body;
pub(crate) use body::clean;
pub(crate) use findings::fix_prompt;
pub mod context;
mod copied;
mod cursor;
mod delegate;
mod edited;
mod file;
mod files;
mod find;
mod findings;
mod groups;
mod message;
mod note;
mod orchestrated;
pub mod picture;
mod refusal;
mod retry;
mod shell;
mod tool;
mod tool_move;

pub use copied::Spawned;
pub use file::{Pressed, decoded};
pub use tool::duration_label;

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use drift_types::event::Event;
use drift_types::process::{ProcessRecord, ProcessState};
use drift_types::session::{MessageWithParts, ModelRef, Part, PartRow, Role, ToolStatus};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::message_scroller::{MessageScroller, MessageScrollerState};
use gpui_kit::component::text::TextViewStyle;
use gpui_kit::{
    AnyElement, App, AppContext as _, Bounds, ClipboardItem, Context, Entity, EventEmitter, FontWeight, HighlightStyle,
    InteractiveElement as _, IntoElement, Overflow, ParentElement as _, Pixels, PlatformInput, Render, RenderImage,
    ScrollDelta, ScrollEvent, ScrollHandle, SharedString, StatefulInteractiveElement as _, StyleRefinement,
    Styled as _, Task, Window, canvas, div, linear_color_stop, linear_gradient, point, prelude::FluentBuilder as _,
    svg,
};

use crate::design::{
    Area, color, control, corner_px, icon_px, motion, px, shimmer, slim, text_in, text_px, touch, type_,
};
use crate::engine::Client;
use crate::i18n::t;
use crate::named::Place;
use crate::tools::Call;
use crate::work::Activity;
use drift_types::task::TaskRecord;
use groups::{At, Group};

/// The transcript's column, as Drift's `max-w-3xl`.
pub const COLUMN: f32 = 768.;
/// How wide the kit's scrollbar is, which nothing over the messages may cover.
pub const SCROLLBAR: f32 = 16.;
/// How tall the fade over the composer is.
const FADE: f32 = 44.;

/// The hover group a message's row is, so its footer shows while the pointer is on it.
const MESSAGE: &str = "message";

/// How many of a conversation's newest messages open with it; the most one request returns.
const PAGE: usize = 200;

/// How many messages may stay while the end is in view, and how many newest ones are kept once there are more.
const MOST: usize = 5 * PAGE;
const KEPT: usize = 3 * PAGE;

/// How long a copy button shows its check.
const COPIED: Duration = Duration::from_millis(2000);

/// A wait shorter than this shows nothing, so a chat that opens at once does not flash.
const BLINK: Duration = Duration::from_millis(150);

/// How long a chat takes to fade in when it opens.
const OPENED: Duration = Duration::from_millis(160);

/// How long a prompt counts as just sent.
const FRESH_MS: i64 = 2000;

/// Whether the open conversation's messages are here.
#[derive(Default)]
enum Arrival {
    #[default]
    Here,
    Soon,
    /// Taking long enough to say so.
    Late,
    Failed(String),
}

pub struct Transcript {
    client: Client,
    arrival: Arrival,
    session_id: Option<String>,
    messages: Vec<MessageWithParts>,
    /// Whether the conversation may hold messages older than the first one here.
    earlier: bool,
    /// A page of older messages is being read.
    reading_earlier: bool,
    /// The message to show once the pages up to it are read.
    seek: Option<Seek>,
    scroller: Entity<MessageScrollerState>,
    running: bool,
    /// Markdown as Drift draws it, with the dark code theme the kit picked.
    pub style: TextViewStyle,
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
    /// Redraws once a second while the conversation or a command it started runs, so their times go on counting.
    ticker: Option<Task<()>>,
    /// The prompt the conversation is undone back to: it and every message after it are hidden.
    revert_at: Option<String>,
    /// How many messages the list shows: those before the undone prompt.
    rows: usize,
    /// Model names by `provider/model`, as the catalog has them.
    models: HashMap<String, String>,
    /// Images sent with prompts, by part, decoded as they are first drawn.
    images: RefCell<HashMap<String, Option<Arc<gpui_kit::Image>>>>,
    /// The audio being played, by its part.
    playing: Option<(String, Task<()>)>,
    /// What folds into rows: shown reasoning and the kinds of calls that group.
    fold: groups::Fold,
    /// How calls, summaries and edited files show, as the user set.
    look: crate::prefs::Look,
    /// Where the pictures replies name are looked for.
    place: Place,
    /// How many of those had been read when the rows were last measured.
    pictured: u64,
    /// The messages scroll up under the window's header, so the first one starts below it.
    pub under_header: bool,
    /// How much of the bottom the composer lies over; the last message ends above it.
    covered: Pixels,
    /// What happened since the conversation began to be read, while it is.
    since: Option<Vec<Event>>,
    /// The read under way; a newer one takes its place.
    newest: Option<Task<()>>,
    shares: RefCell<Option<context::Counted>>,
    /// Where the transcript was drawn last.
    bounds: Rc<Cell<Bounds<Pixels>>>,
    /// Findings the user dismissed in the review panel, by id, which no longer count as open.
    dismissed: HashSet<String>,
    /// The turn is waiting to try its request again, as the engine last said.
    retry: Option<retry::Retrying>,
    /// The conversation is a thread spawned from another, whose first prompt is the instruction it was given.
    spawned: Option<Spawned>,
    /// The messages copied from the conversation it came from are shown.
    copy_shown: bool,
    /// The conversation is one the sidebar lists, not a subagent's, so its subagents can go on in the background.
    sibling: bool,
    /// The workers this conversation launched, as the engine last said.
    tasks: Vec<TaskRecord>,
    /// How far each of those workers has got, by its conversation.
    activity: HashMap<String, Activity>,
    /// The commands this conversation runs in the background, as the engine last said.
    processes: Vec<ProcessRecord>,
    /// What the turn waits on, while it does nothing else.
    waits: Option<String>,
    /// Each command's output pane by part, so one scrolled to its end follows what the command prints.
    scrolls: RefCell<HashMap<String, ScrollHandle>>,
    /// The button that just acted and says so for a moment: a copy's check, or Undo asking to be sure.
    flash: Option<(String, Task<()>)>,
    /// Pictures tool calls returned, read as rows draw them.
    pictures: RefCell<picture::Pictures>,
    /// The search open over the conversation.
    find: Option<find::Find>,
    /// The message the keyboard is on.
    cursor: Option<String>,
    /// Replies have a button that reads them aloud, and the one being read.
    reads: bool,
    reading: Option<String>,
}

/// A message to go to: by its place from the conversation's first, or by its id.
enum Seek {
    At(usize),
    Message(String),
}

/// An undo back to the prompt `message_id`, and its files unless `keep_files`; `text` goes back in the composer.
#[derive(Clone)]
pub struct Undo {
    pub message_id: String,
    pub keep_files: bool,
    pub text: String,
}

/// What a message's row asks the window to do.
#[derive(Clone)]
pub enum TranscriptEvent {
    Revert(Undo),
    /// A new conversation with the history through this reply.
    Fork {
        message_id: String,
    },
    /// Read this reply aloud, or stop reading it.
    ReadAloud(String),
    /// Carry on from a refusal on the model the provider suggested.
    RetryOn(drift_types::session::ModelRef),
    /// Choose another model for the turn waiting to retry.
    SwitchRetryModel,
    /// Open a subagent's own conversation.
    OpenSession(String),
    /// Stop a background command and everything it started.
    StopProcess(String),
    /// Open a file on this computer, at a line when one is given.
    OpenFile {
        path: String,
        line: Option<u32>,
    },
    /// Save a file that was sent with a prompt.
    SaveFile {
        name: String,
        url: String,
    },
    /// Open audio or video that was sent with a prompt in the system's player.
    OpenMedia(file::Pressed),
    /// Send this prompt to the open conversation, behind its turn when one runs.
    Send(String),
    /// Open a picture over the whole window.
    ViewImage(crate::lightbox::Shown),
    /// Follow a link a reply wrote: a web page in the browser, a file in a preview.
    FollowLink(String),
    /// Opens the whole output a command left in a file.
    OpenLog(PathBuf),
    /// Open the review panel on the turn started by prompt `message_id`, at the file `focus`.
    Review {
        message_id: String,
        focus: Option<String>,
    },
    /// Walk through a review's findings in the review panel, from finding `current` when given; a codebase review
    /// names the `files` it read, shown as they are.
    WalkFindings {
        part_id: String,
        current: Option<String>,
        files: Option<Vec<String>>,
    },
    /// The call the turn waits for goes on in the background.
    ToBackground {
        call_id: String,
    },
    /// The turn waits for this background command or subagent before its next step.
    ToFront {
        process_id: Option<String>,
        task_id: Option<String>,
        what: String,
    },
    /// Run a workspace command in the open conversation.
    RunCommand {
        name: String,
        arguments: String,
    },
    /// Undo the compaction prompt `boundary` before a failed summary, and compact again.
    RetryCompaction {
        boundary: String,
    },
}

impl EventEmitter<TranscriptEvent> for Transcript {}

/// What every row of one frame draws from.
pub struct Scene<'a> {
    transcript: &'a Transcript,
    entity: Entity<Transcript>,
    /// Milliseconds since 1970, as the engine stamps its times.
    now: i64,
}

impl Transcript {
    pub fn new(client: Client, cx: &mut Context<Self>) -> Self {
        let scroller = cx.new(|cx| MessageScrollerState::new(0, cx));
        // It speaks up only when the end comes into view or leaves it, which the button to it follows.
        cx.observe(&scroller, |_, _, cx| cx.notify()).detach();
        Self {
            client: client.clone(),
            arrival: Arrival::Here,
            session_id: None,
            messages: Vec::new(),
            earlier: false,
            reading_earlier: false,
            seek: None,
            scroller,
            running: false,
            style: Self::style_now(cx),
            groups: Vec::new(),
            opened: HashMap::new(),
            waiting: HashSet::new(),
            thinking_at: None,
            waits: None,
            #[cfg(feature = "snapshot")]
            open_all: false,
            ticker: None,
            revert_at: None,
            rows: 0,
            models: HashMap::new(),
            images: RefCell::default(),
            playing: None,
            fold: groups::Fold::new(false),
            look: crate::prefs::Look::default(),
            place: Place::new(client.clone(), None),
            pictured: 0,
            bounds: Rc::default(),
            under_header: false,
            covered: px(120.),
            since: None,
            newest: None,
            shares: RefCell::default(),
            dismissed: HashSet::new(),
            retry: None,
            spawned: None,
            copy_shown: false,
            sibling: false,
            tasks: Vec::new(),
            activity: HashMap::new(),
            processes: Vec::new(),
            scrolls: RefCell::default(),
            flash: None,
            pictures: RefCell::default(),
            find: None,
            cursor: None,
            reads: false,
            reading: None,
        }
    }

    pub fn set_models(&mut self, models: HashMap<String, String>, cx: &mut Context<Self>) {
        self.models = models;
        cx.notify();
    }

    fn model_name<'a>(&'a self, model: &'a ModelRef) -> &'a str {
        let id = format!("{}/{}", model.provider, model.model);
        self.models.get(&id).map_or(model.model.as_str(), String::as_str)
    }

    /// Hides the messages from the prompt the conversation was undone back to, or shows them again.
    pub fn set_revert(&mut self, revert_at: Option<String>, cx: &mut Context<Self>) {
        if self.revert_at != revert_at {
            self.revert_at = revert_at;
            self.sync_rows(cx);
            self.scroller.update(cx, |scroller, cx| scroller.scroll_to_end(cx));
            cx.notify();
        }
    }

    /// Where the hidden messages start: the undone prompt, or by its id when that page is not read yet.
    fn shown(&self) -> usize {
        let Some(marker) = self.revert_at.as_deref() else {
            return self.messages.len();
        };
        let at = self.messages.iter().position(|message| message.info.id == marker);
        at.or_else(|| {
            self.messages
                .iter()
                .position(|message| message.info.id.as_str() >= marker)
        })
        .unwrap_or(self.messages.len())
    }

    /// Gives the list as many rows as there are messages to show.
    fn sync_rows(&mut self, cx: &mut Context<Self>) {
        let (rows, shown) = (self.rows, self.shown());
        self.scroller.update(cx, |scroller, cx| match shown > rows {
            true => scroller.append(shown - rows, cx),
            false => scroller.splice(shown..rows, 0, cx),
        });
        self.rows = shown;
        self.count_found();
    }

    /// The newest prompt still shown, which `/undo` goes back to, as its id and its text.
    pub fn last_prompt(&self) -> Option<(String, String)> {
        let shown = &self.messages[..self.shown()];
        let prompt = shown.iter().rev().find(|message| message.info.role == Role::User)?;
        Some((prompt.info.id.clone(), message::text(prompt)))
    }

    /// The prompts an undo hid, newest first, each as its id and its text.
    pub fn undone(&self) -> Vec<(String, String)> {
        self.messages[self.shown()..]
            .iter()
            .rev()
            .filter(|message| message.info.role == Role::User)
            .map(|message| (message.info.id.clone(), message::text(message)))
            .collect()
    }

    /// Markdown as the theme in use draws it.
    pub fn style_now(cx: &App) -> TextViewStyle {
        let mut code_block = StyleRefinement::default();
        if !type_::code().word_wrap {
            // A row of its own width, which the block then scrolls to.
            code_block = code_block.flex().whitespace_nowrap();
            code_block.overflow.x = Some(Overflow::Scroll);
            code_block.overflow.y = Some(Overflow::Scroll);
        }
        let mut table = StyleRefinement::default()
            .rounded(corner_px(10.))
            .bg(color::bg())
            .border_color(color::edge())
            .line_height(text_in(Area::Conversation, 21.));
        // Columns stop at a width that can be read, and the table scrolls to the rest.
        table.overflow.x = Some(Overflow::Scroll);
        let table_head = StyleRefinement::default()
            .bg(color::raised())
            .font_weight(FontWeight::SEMIBOLD);
        // A padding that is whole pixels on every screen: rounded up, it would take the room of a column's last letter.
        let padding = gpui_kit::px(8. * (f32::from(px(16.)) / 8.).round().max(1.));
        // The cells' border is the line between columns, which is left out.
        let table_cell = StyleRefinement::default()
            .px(padding)
            .py(px(8.))
            .border_color(gpui_kit::transparent_black());
        TextViewStyle {
            inline_code: HighlightStyle {
                color: Some(color::accent()),
                ..Default::default()
            },
            is_dark: cx.theme().mode.is_dark(),
            paragraph_gap: gpui_kit::rems(0.7),
            highlight_theme: cx.theme().highlight_theme.clone(),
            code_block,
            ..Default::default()
        }
        .table(table)
        .table_head(table_head)
        .table_cell(table_cell)
    }

    /// How far it is scrolled.
    #[cfg(target_family = "wasm")]
    pub fn top(&self, cx: &App) -> gpui_kit::ListOffset {
        self.scroller.read(cx).logical_scroll_top()
    }

    /// Where the transcript was drawn last.
    pub fn bounds(&self) -> Bounds<Pixels> {
        self.bounds.get()
    }

    /// The file `cited` is the end of, among those the newest message to touch one so named touched.
    pub fn touched(&self, cited: &str) -> Option<PathBuf> {
        self.messages.iter().rev().find_map(|message| {
            let calls = message.parts.iter().filter_map(|part| Call::of(&part.part));
            let files: Vec<&str> = calls.flat_map(|call| call.edited_paths()).collect();
            crate::links::meant(cited, files).map(PathBuf::from)
        })
    }

    /// The part being written now, by id.
    fn live_part(&self) -> Option<&str> {
        let last = self.messages.last().filter(|_| self.running)?;
        let writing = last.info.role == Role::Assistant && last.info.finished_at.is_none();
        last.parts.last().filter(|_| writing).map(|part| part.id.as_str())
    }

    /// Turns a page of a transcript at `bounds` up or down, as the wheel would, by the edge where nothing else scrolls.
    pub fn page(bounds: Bounds<Pixels>, up: bool, window: &Window, cx: &mut App) {
        let page = bounds.size.height * 0.85;
        let event = ScrollEvent {
            position: point(bounds.left() + px(4.), bounds.center().y),
            delta: ScrollDelta::Pixels(point(px(0.), if up { page } else { -page })),
            ..Default::default()
        };
        window.defer(cx, move |window, cx| {
            window.dispatch_event(PlatformInput::Scroll(event), cx);
        });
    }

    pub fn session_id(&self) -> Option<&str> {
        self.session_id.as_deref()
    }

    /// The messages read so far, oldest first.
    pub fn messages(&self) -> &[MessageWithParts] {
        &self.messages
    }

    /// Shows `session_id`; a newer open wins over a slower older one.
    pub fn open(&mut self, session_id: Option<String>, cx: &mut Context<Self>) {
        if self.session_id != session_id {
            self.find = None;
            crate::search::seek("");
            self.cursor = None;
            self.playing = None;
        }
        self.session_id = session_id.clone();
        self.place = Place::new(self.client.clone(), None);
        self.seek = None;
        self.messages.clear();
        *self.shares.get_mut() = None;
        self.images.get_mut().clear();
        self.scrolls.get_mut().clear();
        self.groups.clear();
        self.opened.clear();
        self.thinking_at = None;
        self.earlier = false;
        self.reading_earlier = false;
        self.set_running(false, cx);
        self.retry = None;
        self.tasks.clear();
        self.activity.clear();
        self.processes.clear();
        self.copy_shown = false;
        self.rows = 0;
        self.scroller.update(cx, |scroller, cx| scroller.reset(0, cx));
        self.arrival = Arrival::Here;
        cx.notify();
        let Some(id) = session_id else {
            return;
        };

        self.arrival = Arrival::Soon;
        self.say_if_late(id.clone(), cx);
        self.read_newest(id, cx);
    }

    /// Reads the open conversation as it is now, what is drawn staying until it is here.
    pub fn read_again(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = self.session_id.clone() {
            self.seek = None;
            self.read_newest(id, cx);
        }
    }

    fn read_newest(&mut self, id: String, cx: &mut Context<Self>) {
        self.since = Some(Vec::new());
        let client = self.client.clone();
        let read = cx.spawn(async move |this, cx| {
            let read = client.messages(&id, None, PAGE).await;
            this.update(cx, |this, cx| {
                if this.session_id.as_deref() != Some(id.as_str()) {
                    return;
                }
                let since = this.since.take().unwrap_or_default();
                let messages = match read {
                    Ok(messages) => messages,
                    Err(error) => {
                        this.arrival = Arrival::Failed(error.to_string());
                        return cx.notify();
                    }
                };
                this.arrival = Arrival::Here;
                this.earlier = messages.len() == PAGE;
                this.messages = messages;
                this.regroup_all();
                this.thinking_at = this.thinking().map(|(at, _)| at);
                this.rows = this.shown();
                let rows = this.rows;
                this.scroller.update(cx, |scroller, cx| scroller.reset(rows, cx));
                match this.seek {
                    Some(_) => this.go_on_seeking(cx),
                    None => this.scroller.update(cx, |scroller, cx| scroller.scroll_to_end(cx)),
                }
                // What happened while it was read may not be in it.
                for event in &since {
                    this.apply(event, cx);
                }
                this.search_all();
                this.start_find(cx);
                this.read_for_find(cx);
                cx.notify();
            })
            .ok();
        });
        self.newest = Some(read);
    }

    fn say_if_late(&self, id: String, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(BLINK).await;
            this.update(cx, |this, cx| {
                if this.session_id.as_ref() == Some(&id) && matches!(this.arrival, Arrival::Soon) {
                    this.arrival = Arrival::Late;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// "Loading" at the top while the messages are on their way, or why they could not be read.
    fn arriving(&self, above: f32) -> Option<impl IntoElement + use<>> {
        let said = match &self.arrival {
            Arrival::Here | Arrival::Soon => return None,
            Arrival::Late => shimmer(div(), "chat-loading", t("common.loading")),
            Arrival::Failed(why) => div()
                .max_w(px(COLUMN))
                .mx(px(16.))
                .px(px(12.))
                .py(px(8.))
                .rounded(corner_px(8.))
                .border_1()
                .border_color(color::danger().opacity(0.4))
                .bg(color::danger().opacity(0.1))
                .text_color(color::danger())
                .child(format!("{}: {why}", t("drift.session.transcriptFailed")))
                .into_any_element(),
        };
        let place = div().absolute().top(px(above + 32.)).left_0().right_0();
        Some(place.flex().justify_center().text_size(text_px(14.)).child(said))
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
                // What shows is always the front of the list, so the newly shown rows go above the others.
                let fresh = this.shown().saturating_sub(this.rows);
                this.rows += fresh;
                this.scroller.update(cx, |scroller, cx| scroller.prepend(fresh, cx));
                this.go_on_seeking(cx);
                this.search_earlier(count, cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Whether so much was read that the oldest can go: nothing looks at it while the end is in view.
    fn overfull(&self, cx: &gpui_kit::App) -> bool {
        self.messages.len() > MOST
            && !self.reading_earlier
            && self.find.is_none()
            && self.seek.is_none()
            && self.revert_at.is_none()
            && self.scroller.read(cx).is_following_tail()
    }

    /// Lets the oldest messages go; scrolling up reads them again.
    fn thin(&mut self, cx: &mut Context<Self>) {
        if !self.overfull(cx) {
            return;
        }
        let gone = self.messages.len() - KEPT;
        self.messages.drain(..gone);
        self.messages.shrink_to_fit();
        self.earlier = true;
        self.cursor
            .take_if(|id| self.messages.iter().all(|message| message.info.id != *id));
        self.regroup_all();
        self.thinking_at = self.thinking().map(|(at, _)| at);
        self.rows -= gone;
        self.scroller.update(cx, |scroller, cx| scroller.splice(0..gone, 0, cx));
        cx.notify();
    }

    /// Goes to message `at`, counted from the conversation's first, reading every older page on the way.
    pub fn seek(&mut self, at: usize, cx: &mut Context<Self>) {
        self.seek = Some(Seek::At(at));
        self.go_on_seeking(cx);
        cx.notify();
    }

    /// Goes to the message `message_id`, reading older pages until it is among them.
    pub fn seek_message(&mut self, message_id: String, cx: &mut Context<Self>) {
        self.seek = Some(Seek::Message(message_id));
        self.go_on_seeking(cx);
        cx.notify();
    }

    /// Up to the oldest message while there are older pages, which reads the next; then to the one sought.
    fn go_on_seeking(&mut self, cx: &mut Context<Self>) {
        let target = match &self.seek {
            None => return,
            Some(Seek::At(_)) if self.earlier => 0,
            Some(Seek::At(at)) => (*at).min(self.messages.len().saturating_sub(1)),
            Some(Seek::Message(id)) => match self.messages.iter().position(|message| &message.info.id == id) {
                Some(at) => at,
                None if self.earlier => 0,
                None => {
                    self.seek = None;
                    return;
                }
            },
        };
        let arrived = match &self.seek {
            Some(Seek::Message(id)) => self.messages.get(target).is_some_and(|message| message.info.id == *id),
            _ => !self.earlier,
        };
        if arrived {
            if self.folded_away(target) {
                self.show_copy(true, cx);
            }
            let first = matches!(self.seek.take(), Some(Seek::At(0)));
            if first && self.cursor.is_some() && self.rows > 0 {
                self.ring(0, cx);
            }
        }
        self.scroller.update(cx, |scroller, cx| {
            scroller.scroll_to_item(target, cx);
        });
    }

    pub fn set_running(&mut self, running: bool, cx: &mut Context<Self>) {
        // Any word on the turn's status after a retry's wait means the wait is over.
        if self.retry.take().is_some() {
            self.remeasure_thinking(cx);
            cx.notify();
        }
        if self.running == running {
            return;
        }
        self.running = running;
        self.tick(cx);
        self.rethink(cx);
        self.remeasure_newest_reply(cx);
        cx.notify();
    }

    /// Shows replies' reasoning, or hides it; every row folds again.
    pub fn set_reasoning(&mut self, reasoning: bool, cx: &mut Context<Self>) {
        let fold = groups::Fold {
            reasoning,
            ..self.fold.clone()
        };
        self.refold(fold, cx);
    }

    /// Lets the messages scroll up under the header, or keeps them below it.
    pub fn reach_up(&mut self, under_header: bool, cx: &mut Context<Self>) {
        self.under_header = under_header;
        if self.rows > 0 {
            self.scroller
                .update(cx, |scroller, cx| scroller.remeasure_items(0..1, cx));
        }
        cx.notify();
    }

    pub fn covered(&self) -> Pixels {
        self.covered
    }

    /// Ends the messages above a composer this tall.
    pub fn cover(&mut self, height: Pixels, cx: &mut Context<Self>) {
        self.covered = height;
        if let Some(last) = self.rows.checked_sub(1) {
            self.scroller
                .update(cx, |scroller, cx| scroller.remeasure_items(last..last + 1, cx));
        }
        cx.notify();
    }

    /// Draws every row again in `style`, measured anew since sizes may have changed.
    pub fn restyle(&mut self, style: TextViewStyle, cx: &mut Context<Self>) {
        self.style = style;
        let rows = self.rows;
        self.scroller
            .update(cx, |scroller, cx| scroller.remeasure_items(0..rows, cx));
        cx.notify();
    }

    /// Says whether replies can be read aloud, and which one is.
    pub fn set_reading(&mut self, reads: bool, reading: Option<String>, cx: &mut Context<Self>) {
        (self.reads, self.reading) = (reads, reading);
        cx.notify();
    }

    /// What reply `id` says in words.
    pub fn reply_text(&self, id: &str) -> Option<String> {
        let message = self.messages.iter().find(|message| message.info.id == id)?;
        Some(message::text(message))
    }

    /// The conversation's last reply, once it is written and nothing went wrong with it.
    pub fn finished_reply(&self) -> Option<(String, String)> {
        let last = self.shown().checked_sub(1)?;
        let message = &self.messages[last];
        let well = message.info.role == Role::Assistant && self.problem(last).is_none();
        (well && self.ends_turn(last)).then(|| (message.info.id.clone(), message::text(message)))
    }

    /// Shows calls, summaries and edited files as `look` says; every row folds again.
    pub fn set_look(&mut self, look: crate::prefs::Look, cx: &mut Context<Self>) {
        let kinds = crate::tools::Kind::ALL
            .into_iter()
            .filter(|kind| look.grouped.iter().any(|key| key == kind.key()))
            .collect();
        self.look = look;
        let fold = groups::Fold {
            kinds,
            ..self.fold.clone()
        };
        self.refold(fold, cx);
        let rows = self.rows;
        self.scroller
            .update(cx, |scroller, cx| scroller.remeasure_items(0..rows, cx));
        cx.notify();
    }

    fn refold(&mut self, fold: groups::Fold, cx: &mut Context<Self>) {
        if self.fold == fold {
            return;
        }
        self.fold = fold;
        self.regroup_all();
        self.search_all();
        let rows = self.rows;
        self.scroller
            .update(cx, |scroller, cx| scroller.remeasure_items(0..rows, cx));
        cx.notify();
    }

    /// `--stage thinking`: the turn runs, or only waits on `waits`.
    #[cfg(feature = "snapshot")]
    pub fn stage_thinking(&mut self, waits: Option<String>, cx: &mut Context<Self>) {
        self.set_running(true, cx);
        self.waits = waits;
        self.rethink(cx);
        self.remeasure_thinking(cx);
        self.scroller.update(cx, |scroller, cx| scroller.scroll_to_end(cx));
        cx.notify();
    }

    /// `--stage retry`: the turn runs and waits to try again, as after an overloaded provider.
    #[cfg(feature = "snapshot")]
    pub fn stage_retry(&mut self, cx: &mut Context<Self>) {
        self.set_running(true, cx);
        let now = crate::clock::now_ms();
        self.retry = Some(retry::Retrying {
            attempt: 2,
            message: "Overloaded: the provider is busy, try again shortly.".into(),
            next_at: now + 4_000,
        });
        self.rethink(cx);
        self.remeasure_thinking(cx);
        self.scroller.update(cx, |scroller, cx| scroller.scroll_to_end(cx));
        cx.notify();
    }

    /// `--stage shell`: every command's row opens, the first that went on in the background still runs and has
    /// printed an address, and the first other command ran out of time.
    #[cfg(feature = "snapshot")]
    pub fn stage_shell(&mut self, cx: &mut Context<Self>) {
        let now = crate::clock::now_ms();
        let (mut process, mut timed) = (None, false);
        for row in self.messages.iter_mut().flat_map(|message| message.parts.iter_mut()) {
            let Part::ToolCall { name, metadata, .. } = &mut row.part else {
                continue;
            };
            if name == "bash" {
                self.opened.insert(row.id.clone(), true);
                self.opened.insert(format!("run:{}", row.id), true);
            }
            let meta = metadata.get_or_insert_default();
            match meta.process_id.clone() {
                Some(id) if name == "bash" && process.is_none() => process = Some((id, row.session_id.clone())),
                None if name == "bash" && !timed => {
                    meta.timed_out = Some(true);
                    meta.shell_timeout_ms = Some(Some(120_000));
                    timed = true;
                }
                _ => {}
            }
        }
        if let Some((id, session)) = process {
            let record = serde_json::json!({ "id": id, "sessionId": session, "command": "bun run dev",
                "description": "dev server", "state": "running", "startedAt": now - 75_000,
                "lastLine": "ready in 412 ms", "url": "http://localhost:5173/", "log": "" });
            self.processes = vec![serde_json::from_value(record).expect("a staged process")];
            self.tick(cx);
        }
        let rows = self.rows;
        self.scroller
            .update(cx, |scroller, cx| scroller.remeasure_items(0..rows, cx));
        cx.notify();
    }

    pub fn set_dismissed(&mut self, dismissed: HashSet<String>, cx: &mut Context<Self>) {
        if self.dismissed != dismissed {
            self.dismissed = dismissed;
            self.remeasure_reports(cx);
            cx.notify();
        }
    }

    pub fn set_sibling(&mut self, sibling: bool, cx: &mut Context<Self>) {
        if self.sibling != sibling {
            self.sibling = sibling;
            cx.notify();
        }
    }

    /// Counts on once a second while the turn or a command it started runs, and stops once neither does.
    fn tick(&mut self, cx: &mut Context<Self>) {
        let wanted = self.running
            || self
                .processes
                .iter()
                .any(|process| process.state == ProcessState::Running);
        if wanted == self.ticker.is_some() {
            return;
        }
        self.ticker = wanted.then(|| {
            cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(Duration::from_secs(1)).await;
                    if this.update(cx, |_, cx| cx.notify()).is_err() {
                        break;
                    }
                }
            })
        });
    }

    pub fn set_activity(&mut self, id: &str, activity: &Activity, cx: &mut Context<Self>) {
        if self.activity.get(id) != Some(activity) {
            self.activity.insert(id.into(), activity.clone());
            cx.notify();
        }
    }

    pub fn update_work(&mut self, event: &Event, cx: &mut Context<Self>) {
        match event {
            Event::TaskUpdated { task } => {
                crate::work::upsert(&mut self.tasks, task.clone(), |known| known.id == task.id);
                self.remeasure_delegated(cx);
            }
            Event::ProcessUpdated { process } => {
                crate::work::upsert(&mut self.processes, process.clone(), |known| known.id == process.id);
                self.tick(cx);
                self.remeasure_backgrounded(cx);
            }
            _ => return,
        }
        cx.notify();
    }

    pub fn set_waits(&mut self, waits: Option<String>, cx: &mut Context<Self>) {
        if self.waits != waits {
            self.waits = waits;
            self.remeasure_thinking(cx);
            cx.notify();
        }
    }

    pub fn set_work(
        &mut self,
        tasks: Vec<TaskRecord>,
        activity: HashMap<String, Activity>,
        processes: Vec<ProcessRecord>,
        cx: &mut Context<Self>,
    ) {
        if self.tasks == tasks && self.activity == activity && self.processes == processes {
            return;
        }
        if self.tasks != tasks {
            self.tasks = tasks;
            self.remeasure_delegated(cx);
        }
        self.activity = activity;
        if self.processes != processes {
            self.processes = processes;
            self.tick(cx);
            self.remeasure_backgrounded(cx);
        }
        cx.notify();
    }

    /// The replies ending turns that delegated, whose card lists the files each worker changed.
    fn remeasure_delegated(&self, cx: &mut Context<Self>) {
        let ends: HashSet<usize> = (0..self.messages.len())
            .filter(|index| {
                self.messages[*index]
                    .parts
                    .iter()
                    .any(|row| matches!(&row.part, Part::ToolCall { name, .. } if name == "task"))
            })
            .map(|index| self.turn_end(index))
            .collect();
        for index in ends {
            self.remeasure(index, cx);
        }
    }

    /// The messages holding a command that went on in the background, whose status line follows its process.
    fn remeasure_backgrounded(&self, cx: &mut Context<Self>) {
        let touched: Vec<usize> = (0..self.messages.len())
            .filter(|index| {
                self.messages[*index].parts.iter().any(|row| {
                    crate::tools::Call::of(&row.part)
                        .and_then(|call| call.meta)
                        .is_some_and(|meta| meta.process_id.is_some())
                })
            })
            .collect();
        for index in touched {
            self.remeasure_flow(index, cx);
        }
    }

    /// Whether a command went on in the background and still runs.
    fn runs_on(&self, call: &crate::tools::Call) -> bool {
        let id = call.meta.and_then(|meta| meta.process_id.as_deref());
        id.and_then(|id| self.process(id))
            .is_some_and(|process| process.state == ProcessState::Running)
    }

    fn process(&self, id: &str) -> Option<&ProcessRecord> {
        self.processes.iter().find(|process| process.id == id)
    }

    /// The output pane of the command in part `id`.
    fn scroll(&self, id: &str) -> ScrollHandle {
        self.scrolls.borrow_mut().entry(id.to_string()).or_default().clone()
    }

    /// Puts `text` on the clipboard; the button `key` shows a check for a moment.
    fn copy(&mut self, key: String, text: String, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.flash(key, COPIED, cx);
    }

    /// Marks the button `key` for `lasting`, or until another button is marked.
    fn flash(&mut self, key: String, lasting: Duration, cx: &mut Context<Self>) {
        let clear = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(lasting).await;
            this.update(cx, |this, cx| {
                this.flash = None;
                cx.notify();
            })
            .ok();
        });
        self.flash = Some((key, clear));
        cx.notify();
    }

    fn unflash(&mut self, cx: &mut Context<Self>) {
        if self.flash.take().is_some() {
            cx.notify();
        }
    }

    /// Asks the engine for the pictures rows drew that are not read yet.
    fn read_pictures(&mut self, cx: &mut Context<Self>) {
        for hash in self.pictures.get_mut().take_wanted() {
            let client = self.client.clone();
            let renderer = cx.svg_renderer();
            cx.spawn(async move |this, cx| {
                let blob = client.blob(&hash).await.ok();
                let decoded = cx
                    .background_executor()
                    .spawn(async move { picture::decode(blob?, renderer) })
                    .await;
                this.update(cx, |this, cx| this.picture_read(hash, decoded, cx)).ok();
            })
            .detach();
        }
    }

    /// Keeps a picture just read, and remeasures the rows that show it, which grow by it.
    fn picture_read(&mut self, hash: String, image: Option<Arc<RenderImage>>, cx: &mut Context<Self>) {
        for dropped in self.pictures.get_mut().put(hash.clone(), image) {
            cx.defer(move |cx| cx.drop_image(dropped, None));
        }
        let touched: Vec<usize> = (0..self.messages.len())
            .filter(|index| {
                self.messages[*index].parts.iter().any(|row| {
                    crate::tools::Call::of(&row.part)
                        .is_some_and(|call| picture::hashes(&call).contains(&hash.as_str()))
                })
            })
            .collect();
        for index in touched {
            self.remeasure_flow(index, cx);
        }
        cx.notify();
    }

    fn flashing(&self, key: &str) -> bool {
        self.flash.as_ref().is_some_and(|(flashed, _)| flashed == key)
    }

    /// Markdown as the transcript draws it.
    pub fn style(&self) -> &TextViewStyle {
        &self.style
    }

    /// The pictures of the open conversation's replies, whose relative paths start in its workspace.
    pub fn place(&self) -> Place {
        self.place.clone().shown(self.look.shows(crate::preview::Kind::Image))
    }

    pub fn look_in(&mut self, folder: Option<String>) {
        self.place = self.place.clone().within(folder);
    }

    /// Measures the rows again once a picture a reply names was read.
    fn remeasure_pictured(&mut self, cx: &mut Context<Self>) {
        self.pictured = crate::named::read_so_far();
        let rows = self.rows;
        self.scroller
            .update(cx, |scroller, cx| scroller.remeasure_items(0..rows, cx));
        cx.notify();
    }

    /// Whether the open conversation's turn is waiting to retry.
    pub fn retrying(&self) -> bool {
        self.retry.is_some()
    }

    fn remeasure_thinking(&self, cx: &mut Context<Self>) {
        if let Some(at) = self.thinking_at {
            self.remeasure(at, cx);
        }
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

    /// A call as its row shows it. With no turn running, one still marked at work was cut off with its turn.
    fn call<'a>(&self, part: &'a Part) -> Option<Call<'a>> {
        let mut call = Call::of(part)?;
        if call.active() && !self.running && !self.awaits(part) {
            call.status = ToolStatus::Error;
        }
        Some(call)
    }

    fn awaits(&self, part: &Part) -> bool {
        matches!(part, Part::ToolCall { call_id, .. } if self.waiting.contains(call_id))
    }

    fn part(&self, at: At) -> Option<&PartRow> {
        self.messages.get(at.message)?.parts.get(at.part)
    }

    /// `--stage open` shows every row open and every footer, so a snapshot can look at them.
    fn reveals_all(&self) -> bool {
        #[cfg(feature = "snapshot")]
        return self.open_all;
        #[cfg(not(feature = "snapshot"))]
        false
    }

    fn opened(&self, key: &str) -> Option<bool> {
        if self.reveals_all() {
            return Some(true);
        }
        if self.find_opens(key) {
            return Some(true);
        }
        self.opened.get(key).copied()
    }

    /// Opens a row the user clicked, or closes it; `message` is one the row's flow holds.
    fn toggle(&mut self, key: &str, was_open: bool, message: usize, cx: &mut Context<Self>) {
        self.opened.insert(key.to_string(), !was_open);
        self.find_lets_go(key);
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
        let failed = self.problem(anchor).is_some_and(|problem| !problem.interrupted);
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
        self.groups = groups::group(&self.messages, 0, self.messages.len(), &self.fold);
    }

    /// Folds the flow of replies around `index` again, and remeasures the rows whose groups changed.
    fn regroup(&mut self, index: usize, cx: &mut Context<Self>) {
        let (from, to) = groups::flow_around(&self.messages, index);
        let fresh = groups::group(&self.messages, from, to, &self.fold);
        let changed: Vec<usize> = (from..to)
            .filter(|at| self.groups.get(*at) != fresh.get(at - from))
            .collect();
        self.groups.splice(from..to.min(self.groups.len()), fresh);
        for at in changed.into_iter().chain([index]) {
            self.remeasure(at, cx);
        }
        self.search_again(index);
    }

    /// Takes in an event for the open conversation; others are not its business.
    pub fn apply(&mut self, event: &Event, cx: &mut Context<Self>) {
        let Some(open) = self.session_id.as_deref() else {
            return;
        };
        match event {
            Event::MessageCreated { message } if message.session_id == open && self.index(&message.id).is_some() => {}
            Event::MessageCreated { message } if message.session_id == open => {
                self.messages.push(MessageWithParts {
                    info: message.clone(),
                    parts: Vec::new(),
                });
                self.groups.push(Vec::new());
                self.sync_rows(cx);
                self.regroup(self.messages.len() - 1, cx);
            }
            Event::MessageUpdated { message } if message.session_id == open => {
                if let Some(index) = self.index(&message.id) {
                    self.messages[index].info = message.clone();
                    self.regroup(index, cx);
                }
            }
            Event::MessageRemoved { session_id, message_id } if session_id == open => {
                if let Some(index) = self.index(message_id) {
                    if index < self.rows {
                        self.rows -= 1;
                        self.scroller
                            .update(cx, |scroller, cx| scroller.splice(index..index + 1, 0, cx));
                    }
                    self.messages.remove(index);
                    self.regroup_all();
                    self.thinking_at = None;
                    self.sync_rows(cx);
                    self.search_all();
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
            } if session_id == open => self.append((message_id, part_id), delta, *offset, cx),
            Event::SessionRetry {
                session_id,
                attempt,
                message,
                next_at,
            } if session_id == open => {
                self.retry = Some(retry::Retrying {
                    attempt: *attempt,
                    message: message.clone(),
                    next_at: *next_at,
                });
                self.remeasure_thinking(cx);
            }
            _ => return,
        }
        if let Some(since) = &mut self.since {
            since.push(event.clone());
        }
        self.rethink(cx);
        cx.notify();
    }

    fn index(&self, message_id: &str) -> Option<usize> {
        self.messages.iter().rposition(|message| message.info.id == message_id)
    }

    /// Remeasures message `index`, and the next one drawn, whose room above goes by how this one ends.
    fn remeasure(&self, index: usize, cx: &mut Context<Self>) {
        if index < self.rows {
            let next = (index + 1..self.rows).find(|next| !self.silent(*next));
            let to = next.map_or(index + 1, |next| next + 1);
            self.scroller.update(cx, |scroller, cx| {
                scroller.remeasure_items(index..to, cx);
            });
        }
    }

    /// Remeasures the rows message `index` draws in: its own, and that of the group above its parts may have joined,
    /// which draws in its first message's.
    fn remeasure_flow(&self, index: usize, cx: &mut Context<Self>) {
        let head = (0..index)
            .rev()
            .take_while(|at| groups::goes_on(&self.messages[*at]))
            .find(|at| self.groups.get(*at).is_some_and(|groups| !groups.is_empty()));
        for at in head.into_iter().chain([index]) {
            self.remeasure(at, cx);
        }
    }

    fn put(&mut self, part: PartRow, cx: &mut Context<Self>) {
        let Some(index) = self.index(&part.message_id) else {
            return;
        };
        // A finished review report may settle the outcomes an earlier card shows.
        let reports = matches!(&part.part, Part::ToolCall { name, .. } if name == "report_findings");
        let parts = &mut self.messages[index].parts;
        match parts.iter_mut().find(|row| row.id == part.id) {
            Some(row) => *row = part,
            None => parts.push(part),
        }
        self.regroup(index, cx);
        self.remeasure_flow(index, cx);
        if self.messages[index].info.role == Role::User {
            self.remeasure_newest_reply(cx);
        }
        if reports {
            self.remeasure_reports(cx);
        }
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
            false => {
                self.remeasure(index, cx);
                self.search_again(index);
            }
        }
    }

    /// What went wrong with the reply at `index`.
    fn problem(&self, index: usize) -> Option<message::Problem> {
        message::problem_at(&self.messages, index, self.running)
    }

    fn ends_turn(&self, index: usize) -> bool {
        edited::ends_turn(&self.messages, index, self.running)
    }

    /// Remeasures the newest reply, whose footer comes and goes with what follows it and whether the turn runs.
    fn remeasure_newest_reply(&self, cx: &mut Context<Self>) {
        let replied = |message: &MessageWithParts| message.info.role == Role::Assistant;
        if let Some(index) = self.messages.iter().rposition(replied) {
            self.remeasure(index, cx);
        }
    }

    /// What the last message drawn above `index` ends with.
    fn above(&self, index: usize) -> Option<message::Kind> {
        let above = (0..index).rev().find(|above| !self.silent(*above))?;
        Some(message::ends_with(self, above))
    }

    /// Whether message `index` draws nothing: all it holds joined the group above, with nothing of its own.
    fn silent(&self, index: usize) -> bool {
        if self.folded_away(index) {
            return true;
        }
        let message = &self.messages[index];
        let info = &message.info;
        groups::goes_on(message)
            && self.groups.get(index).is_none_or(Vec::is_empty)
            && !info.summary
            && !self.ends_turn(index)
            && self.thinking_at != Some(index)
            && !message::has_word(self, index)
    }

    fn render_message(&self, entity: Entity<Self>, index: usize, now: i64) -> AnyElement {
        let Some(message) = self.messages.get(index).filter(|_| !self.folded_away(index)) else {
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
            Role::User => message::user(&scene, index, thinking),
            Role::Assistant => {
                let groups = self.groups.get(index).map_or(&[][..], Vec::as_slice);
                message::assistant(&scene, index, groups, thinking, self.ends_turn(index))
            }
        };
        let body = match self.copied(index) {
            true => div()
                .border_l_2()
                .border_color(color::edge())
                .pl(px(12.))
                .child(body)
                .into_any_element(),
            false => body,
        };
        // What the user just sent rises in; a reply grows as it is written instead.
        let fresh = message.info.role == Role::User && now - message.info.created_at < FRESH_MS;
        let body = match fresh {
            true => {
                let id = SharedString::from(format!("sent-in-{}", message.info.id));
                motion::rise_in(div().child(body), id, motion::ENTER).into_any_element()
            }
            false => body,
        };
        div()
            .id(SharedString::from(format!("message-{}", message.info.id)))
            .group(MESSAGE)
            .w_full()
            .flex()
            .justify_center()
            .px(px(16.))
            .child(
                div()
                    .relative()
                    .w_full()
                    .max_w(px(COLUMN))
                    .children(copied::line(&scene, index))
                    .child(body)
                    .children(self.ring_for(&message.info.id)),
            )
            .into_any_element()
    }
}

impl Render for Transcript {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.pictures.get_mut().next_frame();
        let this = cx.entity();
        if self.pictured != crate::named::read_so_far() {
            let this = this.clone();
            cx.defer(move |cx| this.update(cx, Self::remeasure_pictured));
        }
        if self.overfull(cx) {
            let this = this.clone();
            cx.defer(move |cx| this.update(cx, Self::thin));
        }
        let more = self.earlier && !self.reading_earlier && !self.folded_away(0);
        let now = crate::clock::now_ms();
        let above = if self.under_header {
            20. + crate::app::HEADER
        } else {
            20.
        };
        // A search ends the list clear of the header and the composer, so a match is never shown behind one.
        let finding = self.finding();
        let over = px(if finding { above - 20. } else { 0. });
        // So does a composer with no room beside it for the scrollbar, which then ends above it.
        let wide = self.bounds.get().size.width > px(COLUMN + 4. * SCROLLBAR);
        let under = match finding || slim() || (touch() && !wide) {
            true => self.covered,
            false => px(0.),
        };
        let rows = MessageScroller::new("transcript", self.scroller.clone(), move |index, _, cx: &mut App| {
            if index == 0 && more {
                let this = this.clone();
                cx.defer(move |cx| this.update(cx, Self::read_earlier));
            }
            let transcript = this.read(cx);
            let row = transcript.render_message(this.clone(), index, now);
            let (pictures, views) = (transcript.pictures.borrow().wants(), transcript.wants_views());
            if pictures {
                let this = this.clone();
                cx.defer(move |cx| this.update(cx, Self::read_pictures));
            }
            if views {
                let this = this.clone();
                cx.defer(move |cx| this.update(cx, Self::make_views));
            }
            row
        })
        .jump_button(false)
        .with_row_style(StyleRefinement::default().pb(px(0.)))
        .with_list_style(
            StyleRefinement::default()
                .pt(px(above) - over)
                .pb(self.covered + px(24.) - under),
        );

        let bounds = self.bounds.clone();
        let measure = canvas(move |now, _, _| bounds.set(now), |_, (), _, _| {});
        let empty = self.messages.is_empty();
        let opened = SharedString::from(format!(
            "chat-in-{}-{empty}",
            self.session_id.as_deref().unwrap_or_default()
        ));
        let rows = motion::fade_in(div().size_full().pt(over).pb(under).child(rows), opened, OPENED);
        div()
            .relative()
            .size_full()
            .min_h_0()
            .child(measure.absolute().size_full())
            .child(rows)
            .children(self.arriving(above))
            .when(!finding, |chat| chat.child(self.fade()).child(self.jump_button(cx)))
    }
}

impl Transcript {
    /// The messages fading out just above the composer.
    fn fade(&self) -> impl IntoElement + use<> {
        div()
            .absolute()
            .left_0()
            .right(gpui_kit::px(SCROLLBAR))
            .bottom(self.covered)
            .h(px(FADE))
            .bg(linear_gradient(
                0.,
                linear_color_stop(color::bg().opacity(0.96), 0.),
                linear_color_stop(color::bg().opacity(0.), 1.),
            ))
    }

    /// The round button over the composer that goes to the newest message, there while the end is out of view.
    fn jump_button(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let away = self.scroller.read(cx).is_scrolled_up();
        let button = div()
            .id("jump-to-latest")
            .flex()
            .items_center()
            .justify_center()
            .size(px(36.))
            .rounded_full()
            .border_1()
            .border_color(color::edge_strong())
            .bg(color::overlay().opacity(0.95))
            .shadow_lg()
            .child(
                svg()
                    .path("icons/arrow-down.svg")
                    .size(icon_px(16.))
                    .text_color(color::ink_muted()),
            )
            .when(away, |button| {
                let button = button
                    .block_mouse_except_scroll()
                    .cursor_pointer()
                    .hover(|button| button.bg(color::raised()).border_color(color::accent().opacity(0.5)))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.scroller.update(cx, |scroller, cx| scroller.scroll_to_end(cx));
                    }));
                control::hinted(button, t("drift.chat.scrollToLatest"))
            });
        let place = div()
            .absolute()
            .left_0()
            .right_0()
            .bottom(self.covered + px(8.))
            .flex()
            .justify_center()
            .child(button);
        motion::switch(place, "jump-button", (None, away), |place, at| {
            place.opacity(at).mb(px(-8. * (1. - at)))
        })
    }
}
