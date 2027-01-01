//! The window: sidebar, chat header, transcript and composer, kept in step with the engine's events.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::pin::pin;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use crate::Args;
use crate::attention::Attention;
use crate::choice::{self, Choice, Pick};
use crate::design::{
    Area, Sizes, ZOOM, color, control, corner_px, icon_px, motion, px, settled, text_px, type_, within,
};
use crate::engine::{Client, Control, Error, Frame};
use crate::host::{Host, Started};
use crate::i18n::{t, t_with};
use crate::mention::MentionState;
use crate::picker::{Picker, PickerEvent};
use crate::prefs::Prefs;
use crate::slash::SlashState;
use crate::transcript::{Spawned, Transcript, TranscriptEvent, Undo};
use drift_types::api::providers::ProviderStatus;
use drift_types::config::WorkspaceConfig;
use drift_types::config::agent::Agent;
use drift_types::config::command::Command as WorkspaceCommand;
use drift_types::event::{Event, SessionStatus};
use drift_types::permission::Request as PermissionRequest;
use drift_types::question::Request as QuestionRequest;
use drift_types::session::revert::Undone;
use drift_types::session::{ModelRef, Part, Session, Visibility};
use drift_types::turn::Prompt;
use drift_types::workspace::Workspace;
use futures_util::future::{Either, select, try_join_all};
use futures_util::try_join;
use tokio::sync::mpsc::UnboundedReceiver;

use gpui_kit::component::input::{Copy, Escape, Input, InputEvent, Position, TextareaState};
use gpui_kit::{
    AnyElement, App, AppContext as _, AsyncApp, Autocapitalize, Bounds, ClickEvent, ClipboardItem, Context,
    DragMoveEvent, Entity, ExternalPaths, Focusable as _, Image, ImageFormat, InteractiveElement as _, IntoElement,
    KeyDownEvent, ParentElement as _, Pixels, Render, StatefulInteractiveElement as _, Styled as _, Subscription, Task,
    WeakEntity, Window, WindowControlArea, canvas, div, prelude::FluentBuilder as _, svg,
};

/// How long after losing the engine it is looked for again, doubling up to the longest.
const FIRST_WAIT: Duration = Duration::from_millis(500);
const LONGEST_WAIT: Duration = Duration::from_secs(8);
/// Missing more events than this, everything is read as it is now rather than gone through; and so when this many wait.
const FAR_BEHIND: u64 = 300;
const SWAMPED: usize = 4000;

pub struct WorkspaceEntry {
    pub info: Workspace,
    pub icon: Option<Arc<Image>>,
    pub sessions: Vec<Session>,
    /// How many of its conversations the sidebar lists before "Load more".
    pub shown: usize,
}

/// How many of a workspace's conversations are read at once.
pub const SESSIONS: usize = 60;
/// How many of a workspace's conversations the sidebar lists before "Load more".
pub const SHOWN: usize = 5;
/// How tall the header is.
pub const HEADER: f32 = 44.;
/// How far its title and tools stay from the column of messages for these to scroll up between them.
const HEADER_AWAY: f32 = 16.;
/// The width the chat keeps before the panels beside it give way.
const CHAT: f32 = 360.;

/// What the engine holds that the window shows, read in one go: at start, and again after falling too far behind.
struct Loaded {
    workspaces: Vec<(Workspace, Vec<Session>)>,
    providers: Vec<ProviderStatus>,
    permissions: Vec<PermissionRequest>,
    accept_all: bool,
    questions: Vec<QuestionRequest>,
}

impl Loaded {
    async fn read(client: &Client) -> Result<Self, Error> {
        let listed = client.workspaces().await?;
        // At once, as each is a round trip when the engine is on another computer.
        let sessions = try_join_all(listed.iter().map(|workspace| client.sessions(&workspace.id, SESSIONS)));
        let (sessions, providers, permissions, settings, questions) = try_join!(
            sessions,
            client.providers(),
            client.permissions(),
            client.settings(),
            client.questions(),
        )?;
        Ok(Self {
            workspaces: listed.into_iter().zip(sessions).collect(),
            providers,
            permissions,
            accept_all: settings.auto_accept_all.unwrap_or_default(),
            questions,
        })
    }
}

/// Whether `frame` is the hello of the engine `heard` is from, with too much gone by since to go through.
fn far_behind(frame: &Frame, heard: Option<&(String, u64)>) -> bool {
    matches!((frame, heard), (Frame::Control(Control::Hello { instance, seq, .. }), Some((known, last)))
        if known == instance && seq.saturating_sub(*last) > FAR_BEHIND)
}

/// Ends when the window is seen again after a while out of sight, which only a page is.
async fn comes_back(returns: &mut UnboundedReceiver<()>) {
    if returns.recv().await.is_none() {
        std::future::pending::<()>().await;
    }
}

pub struct Shell {
    pub client: Client,
    pub host: Host,
    pub wheel: Entity<crate::wheel::Wheel>,
    /// How wide the header's title, its tools and the header itself were drawn last.
    header_widths: Rc<Cell<[Pixels; 3]>>,
    pub workspaces: Vec<WorkspaceEntry>,
    /// The workspaces were read, so having none means there are none.
    pub loaded: bool,
    /// What another app shared, until a conversation is chosen for it.
    pub shared: Option<crate::shared::Shared>,
    /// Every provider with its models, as the catalog lists them now.
    pub providers: Vec<ProviderStatus>,
    /// The agents each workspace defines, read when it is first chosen.
    agents: HashMap<String, Vec<Agent>>,
    /// The commands each workspace defines, read with its agents.
    pub commands: HashMap<String, Vec<WorkspaceCommand>>,
    pub drafts: crate::drafts::Drafts,
    pub sending: crate::send::Sending,
    pub voice: crate::voice::Voice,
    pub slash: SlashState,
    pub mention: MentionState,
    /// Files going with the next prompt, and the number the next one staged takes.
    pub attachments: Vec<crate::attach::Staged>,
    pub next_attachment: u64,
    /// Files from outside are being dragged over the window.
    pub dropping: bool,
    /// The base the window is drawn in.
    pub theme: String,
    pub prefs: Prefs,
    pub alerts: crate::alerts::Alerts,
    pub visits: crate::nav::Visits,
    /// Every conversation's calls run without asking.
    pub accept_all: bool,
    /// The sidebar's width now, which follows a drag of its edge before it is kept.
    pub sidebar_width: f32,
    pub review_width: f32,
    pub browser_width: f32,
    pub debug_width: f32,
    pub debug: Option<crate::debug::Debug>,
    pub lightbox: Option<crate::lightbox::Lightbox>,
    pub preview: Option<crate::preview::Preview>,
    pub browsers: crate::browser::Browsers,
    /// The review panel right of the chat, when open.
    pub review: Option<crate::review::ReviewPanel>,
    /// Findings dismissed in the review panel, by id, for as long as the app runs.
    pub dismissed_findings: HashSet<String>,
    /// Comments on review lines, sent with the next prompt.
    pub comments: Vec<crate::comments::Comment>,
    pub next_comment: u64,
    /// What was picked in the composer for a conversation and not yet sent with a prompt.
    picks: HashMap<String, Pick>,
    pub agent_picker: Entity<Picker>,
    pub model_picker: Entity<Picker>,
    pub level_picker: Entity<Picker>,
    /// What the review panel compares, chosen from its header.
    pub review_source: Entity<Picker>,
    /// What went wrong last, or what an action left as it was, shown over the composer until the next send.
    pub notice: Option<Notice>,
    /// The list of prompts an undo hid is open over the composer.
    pub undone_open: bool,
    /// Plan usage by provider, asked for when the context meter is looked at.
    pub usage: crate::usage::Usage,
    /// The model picker was opened to move a turn waiting to retry onto another model.
    retry_switch: bool,
    /// Ultra for the conversation the next prompt starts.
    pub ultra_next: bool,
    /// The account `/account` picked for the conversation the next prompt starts.
    pub draft_account: Option<crate::account::DraftAccount>,
    pub docks: crate::dock::Docks,
    pub selected_workspace: Option<String>,
    pub transcript: Entity<Transcript>,
    pub composer: Entity<TextareaState>,
    pub running: HashSet<String>,
    /// Conversations whose last prompt the engine refused, until the next is sent.
    pub failed: HashSet<String>,
    pub work: crate::work::Work,
    /// The calls and questions waiting on the user, from every conversation.
    pub attention: Attention,
    pub queue: crate::queue::Queue,
    pub menus: crate::menus::Menus,
    pub modal: crate::modal::ModalState,
    pub search: crate::search::Search,
    pub find_bar: crate::find::FindBar,
    pub sidebar_keys: crate::sidebar_keys::SidebarKeys,
    pub reorder: crate::reorder::Reorder,
    /// The newest `/btw` question and its answer.
    pub aside: Option<crate::aside::Aside>,
    #[cfg(feature = "snapshot")]
    pub stage: Option<String>,
    pub logos: crate::logos::Logos,
    /// Which line the empty pane shows.
    pub line: i64,
    pub splash: Option<crate::splash::Shown>,
    /// What the composer's placeholder says now, so it is set only when that changes.
    pub placeholder: String,
    pub settling: crate::placement::Settling,
    /// The user's picture behind the conversation.
    pub backdrop: Option<Arc<gpui_kit::RenderImage>>,
    /// The engine answers; one on another computer can be out of reach for a while.
    pub reached: bool,
    /// A phone's list of conversations.
    pub drawer: crate::drawer::Drawer,
    /// Up while the sidebar slides in or out.
    pub sidebar_moving: Option<Task<()>>,
    /// The language the boxes that outlive a draw were worded in, by id.
    spoken: &'static str,
    pub room: crate::phone::Room,
    pub subscriptions: Vec<Subscription>,
}

pub struct Notice {
    pub text: String,
    pub error: bool,
}

/// How a prompt goes out: now, which steers a running turn; behind it; or as the first of a new worktree.
#[derive(Clone, Copy, PartialEq)]
enum Way {
    Now,
    Queued,
    InWorktree,
}

/// Puts on the user's look, or `theme` where one is named, saying which it is.
pub fn dress(prefs: &Prefs, theme: &str, cx: &mut App) -> String {
    let theme = match theme {
        "" => prefs.theme.clone().unwrap_or_default(),
        named => named.to_string(),
    };
    crate::i18n::speak(prefs.language.as_deref());
    // The kit would mirror itself for an Arabic system; the views around it cannot.
    gpui_kit::base::LayoutDirection::Ltr.set_global(cx);
    // A popup on a surface of its own above the window covers the tooltips, which are drawn in it.
    gpui_kit::base::set_popups_beyond_window(false, cx);
    crate::design::type_::set_faces(prefs.ui_font.as_deref(), prefs.code_font.as_deref());
    crate::design::type_::set_code(prefs.code);
    crate::design::set_sizes(prefs.sizes);
    color::set_custom(&prefs.custom_theme);
    color::apply(&theme, prefs.accent.as_deref(), cx);
    theme
}

/// Opens the window on `client`'s engine and runs until it closes.
pub fn run(client: Client, args: Args, started: Started) {
    crate::host::application()
        .with_assets(crate::assets::Assets)
        .run(move |cx| {
            gpui_kit::init(cx);
            started.prepare(cx);
            let mut args = args;
            let prefs = Prefs::load(&args.data_dir, None);
            args.theme = dress(&prefs, &args.theme, cx);
            let options = started.window(&args, &prefs, cx);
            let opened = gpui_kit::open_window(options, cx, move |window, cx| {
                let shell = cx.new(|cx| {
                    let mut shell = Shell::new((client, started.host(cx)), &args, window, cx);
                    started.follow(&args, &mut shell, window, cx);
                    shell
                });
                crate::host::framed(shell, &args, window, cx)
            });
            cx.spawn(async move |_| {
                opened.await.expect("the window opens");
                crate::startup::mark("window open");
            })
            .detach();
            crate::highlight::start(cx);
        });
}

impl Shell {
    pub fn new((client, host): (Client, Host), args: &Args, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let prefs = Prefs::load(&args.data_dir, args.computer.as_deref());
        let transcript = cx.new(|cx| {
            let mut transcript = Transcript::new(client.clone(), cx);
            transcript.set_reasoning(prefs.show_reasoning, cx);
            transcript.set_look(prefs.look.clone(), cx);
            transcript.set_reading(prefs.voice.read_aloud, None, cx);
            transcript
        });
        let composer = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder(t("prompt.placeholder.simple"))
                .autocorrect(true)
                .autocapitalize(Autocapitalize::Sentences)
                .auto_grow(1, 8)
                .submit_on_enter(true)
        });
        let submitted = cx.subscribe_in(
            &composer,
            window,
            |this, _, event: &InputEvent, window, cx| match event {
                InputEvent::PressEnter { shift: false, .. } => this.send(window, cx),
                InputEvent::Change => {
                    this.slash_edited(cx);
                    this.mention_edited(window, cx);
                }
                _ => {}
            },
        );

        let (attention, typing) = Attention::new(window, cx);
        let (queue, editing) = crate::queue::Queue::new(window, cx);
        let (menus, renaming) = crate::menus::Menus::new(window, cx);
        let (modal, naming) = crate::modal::ModalState::new(window, cx);
        let (search, searching) = crate::search::Search::new(window, cx);
        let (find_bar, finding) = crate::find::FindBar::new(window, cx);
        let asked = cx.subscribe_in(
            &transcript,
            window,
            |this, _, event: &TranscriptEvent, window, cx| match event {
                TranscriptEvent::Revert(undo) => this.revert(undo, window, cx),
                TranscriptEvent::Fork { message_id } => this.fork(Some(message_id.clone()), window, cx),
                TranscriptEvent::ReadAloud(id) => this.toggle_reading(id, cx),
                TranscriptEvent::RetryOn(model) => this.retry_on(model.clone(), cx),
                TranscriptEvent::OpenSession(id) => this.open(Some(id.clone()), window, cx),
                TranscriptEvent::StopProcess(id) => this.stop_process(id.clone(), cx),
                TranscriptEvent::WalkFindings {
                    part_id,
                    current,
                    files,
                } => this.walk_findings(part_id.clone(), current.clone(), files.clone(), cx),
                TranscriptEvent::Review { message_id, focus } => {
                    if let Some(session) = this.open_session(cx) {
                        let source = crate::review::Source::Turn {
                            session,
                            message: message_id.clone(),
                        };
                        this.open_review(source, focus.clone(), cx);
                    }
                }
                TranscriptEvent::ToBackground { call_id } => {
                    if let Some(session) = this.open_session(cx) {
                        this.move_to_background(session, call_id.clone(), cx);
                    }
                }
                TranscriptEvent::ToFront {
                    process_id,
                    task_id,
                    what,
                } => {
                    if let Some(session) = this.open_session(cx) {
                        let front = drift_types::api::FrontBody {
                            process_id: process_id.clone(),
                            task_id: task_id.clone(),
                        };
                        this.bring_to_front(session, front, what.clone(), cx);
                    }
                }
                TranscriptEvent::Send(text) => this.send_text(text.clone(), cx),
                TranscriptEvent::ViewImage(shown) => this.open_lightbox(shown.clone(), window, cx),
                TranscriptEvent::OpenLog(path) => this.open_outside(path, cx),
                TranscriptEvent::FollowLink(url) => this.follow_link(url, None, window, cx),
                TranscriptEvent::OpenFile { path, line } => this.open_file(path, *line, cx),
                TranscriptEvent::SaveFile { name, url } => this.save_sent(name, url, cx),
                TranscriptEvent::OpenMedia(media) => this.open_media(media, cx),
                TranscriptEvent::RunCommand { name, arguments } => {
                    this.run_workspace_command(name.clone(), arguments.clone(), window, cx)
                }
                TranscriptEvent::SwitchRetryModel => {
                    this.retry_switch = true;
                    this.model_picker.update(cx, |picker, cx| picker.show(window, cx));
                }
                TranscriptEvent::RetryCompaction { boundary } => this.retry_compaction(boundary.clone(), cx),
            },
        );
        let mut subscriptions = vec![submitted, asked, editing, renaming, naming, searching, finding];
        subscriptions.extend(typing);
        subscriptions.push(Self::hear_unfocused(window, cx));
        subscriptions.push(cx.observe_global::<crate::paths::Copied>(|shell, cx| {
            let path = cx.global::<crate::paths::Copied>().0.clone();
            shell.inform_briefly(t_with("drift.path.copied", &[("path", &path)]), cx);
        }));
        let mut picker = |name, label, picked: fn(&mut Self, &str, &mut Context<Self>), cx: &mut Context<Self>| {
            let manage = (name == "pick-model").then_some("dialog.model.manage");
            let picker = cx.new(|cx| {
                let picker = Picker::new(name, label, window, cx);
                match manage {
                    Some(hint) => picker.managed(hint),
                    None => picker,
                }
            });
            let chosen = move |this: &mut Self,
                               _: &Entity<Picker>,
                               event: &PickerEvent,
                               window: &mut Window,
                               cx: &mut Context<Self>| {
                match event {
                    PickerEvent::Picked(id) => picked(this, id, cx),
                    PickerEvent::Closed => this.rest(window, cx),
                    PickerEvent::Manage => this.open_models(window, cx),
                    PickerEvent::Footer(mode) => this.toggle_mode(mode, cx),
                }
            };
            subscriptions.push(cx.subscribe_in(&picker, window, chosen));
            picker
        };
        let agent_picker = picker("pick-agent", "command.category.agent", Self::pick_agent, cx);
        let model_picker = picker("pick-model", "command.category.model", Self::pick_model, cx);
        let level_picker = picker("pick-level", "drift.composer.thinkingLevel", Self::pick_level, cx);
        let review_source = picker("review-source", "drift.review.source", Self::pick_review_source, cx);
        let mut shell = Self {
            client,
            host,
            wheel: cx.new(|_| Default::default()),
            header_widths: Rc::default(),
            workspaces: Vec::new(),
            loaded: false,
            shared: None,
            providers: Vec::new(),
            agents: HashMap::new(),
            commands: HashMap::new(),
            drafts: Default::default(),
            voice: Default::default(),
            slash: SlashState::default(),
            mention: MentionState::default(),
            attachments: Vec::new(),
            next_attachment: 0,
            dropping: false,
            theme: args.theme.clone(),
            alerts: Default::default(),
            visits: Default::default(),
            accept_all: false,
            sidebar_width: crate::arrange::saved_width(prefs.sidebar_width),
            review_width: crate::review::saved_width(prefs.review_width),
            browser_width: crate::browser::saved_width(prefs.browser_width),
            debug_width: crate::debug::saved_width(prefs.debug_width),
            debug: None,
            lightbox: None,
            preview: None,
            browsers: Default::default(),
            review: None,
            dismissed_findings: HashSet::new(),
            comments: Vec::new(),
            next_comment: 0,
            prefs,
            picks: HashMap::new(),
            agent_picker,
            model_picker,
            level_picker,
            review_source,
            notice: None,
            undone_open: false,
            usage: Default::default(),
            retry_switch: false,
            ultra_next: false,
            sending: Default::default(),
            draft_account: None,
            docks: Default::default(),
            selected_workspace: None,
            transcript,
            composer,
            running: HashSet::new(),
            failed: HashSet::new(),
            work: crate::work::Work::default(),
            attention,
            queue,
            menus,
            modal,
            search,
            find_bar,
            sidebar_keys: crate::sidebar_keys::SidebarKeys::new(window, cx),
            reorder: Default::default(),
            aside: None,
            #[cfg(feature = "snapshot")]
            stage: args.stage.clone(),
            logos: Default::default(),
            line: crate::empty::line(),
            splash: None,
            placeholder: t("prompt.placeholder.simple").into(),
            settling: None,
            backdrop: None,
            reached: true,
            drawer: crate::drawer::Drawer::default(),
            sidebar_moving: None,
            spoken: crate::i18n::spoken().id,
            room: crate::phone::Room::default(),
            subscriptions,
        };
        shell.listen(cx);
        shell.read_backdrop(cx);
        if shell.prefs.splash.on {
            shell.show_splash(cx);
        }
        window.on_next_frame(|_, _| crate::startup::mark("first frame"));
        if let Some(id) = args.session.clone() {
            if let Some(text) = args.prompt.clone() {
                shell.submit(id.clone(), (text, Way::Now), window, cx);
            }
            shell.open(Some(id), window, cx);
            if let Some(at) = args.at {
                shell.transcript.update(cx, |transcript, cx| transcript.seek(at, cx));
            }
        } else if args.snapshot.is_none() {
            shell.selected_workspace = shell.prefs.workspace.clone();
            shell.open(shell.prefs.session.clone(), window, cx);
        }
        #[cfg(feature = "snapshot")]
        crate::stage::run(&mut shell, window, cx);
        if let Some(path) = args.snapshot.clone() {
            snapshot(path, args.wait, window, cx);
        }
        shell
    }

    /// Follows the engine for as long as the window lives: everything is read at the hello, and again
    /// whenever the socket says too much went by to replay.
    fn listen(&self, cx: &mut Context<Self>) {
        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            let (mut heard, mut wait) = (None, FIRST_WAIT);
            let mut returns = crate::host::returns();
            'connect: loop {
                let mut socket = client.events(heard.as_ref().map(|(_, seq)| *seq));
                loop {
                    let next = {
                        let (frame, returned) = (pin!(socket.frames.recv()), pin!(comes_back(&mut returns)));
                        match select(frame, returned).await {
                            Either::Left((frame, _)) => frame,
                            // Asleep, it may have lost its engine without hearing so.
                            Either::Right(_) => continue 'connect,
                        }
                    };
                    let Some(frame) = next else {
                        break;
                    };
                    if far_behind(&frame, heard.as_ref()) || socket.frames.len() > SWAMPED {
                        heard = None;
                        continue 'connect;
                    }
                    match Self::take_frame(&this, &client, frame, &mut heard, cx).await {
                        Ok(true) => wait = FIRST_WAIT,
                        // Events alone would leave what could not be read as it was.
                        Ok(false) => {
                            heard = None;
                            break;
                        }
                        Err(_) => return,
                    }
                }
                // The engine is elsewhere and the way to it was cut: what was missed comes once it is back.
                if this.update(cx, |this, cx| this.set_reached(false, cx)).is_err() {
                    return;
                }
                let (waited, returned) = (
                    pin!(cx.background_executor().timer(wait)),
                    pin!(comes_back(&mut returns)),
                );
                wait = match select(waited, returned).await {
                    Either::Left(_) => (wait * 2).min(LONGEST_WAIT),
                    Either::Right(_) => FIRST_WAIT,
                };
            }
        })
        .detach();
    }

    /// Applies one frame; `heard` is the engine run it came from and the last event heard of it. `false` when
    /// everything had to be read and could not be.
    async fn take_frame(
        this: &WeakEntity<Self>,
        client: &Client,
        frame: Frame,
        heard: &mut Option<(String, u64)>,
        cx: &mut AsyncApp,
    ) -> gpui_kit::Result<bool> {
        match frame {
            Frame::Control(Control::Hello { instance, seq, .. }) => {
                this.update(cx, |this, cx| this.set_reached(true, cx))?;
                if heard.as_ref().is_some_and(|(known, _)| *known == instance) {
                    return Ok(true);
                }
                *heard = Some((instance, seq));
            }
            Frame::Control(Control::Resync { seq }) => {
                if let Some((_, last)) = heard {
                    *last = seq;
                }
            }
            Frame::Control(_) => return Ok(true),
            Frame::Event(envelope) => {
                if let Some((_, last)) = heard {
                    *last = envelope.seq;
                }
                this.update(cx, |this, cx| this.on_event(envelope.event, cx))?;
                return Ok(true);
            }
        }
        let loaded = Loaded::read(client).await;
        this.update(cx, |this, cx| this.hydrate(loaded, cx))
    }

    fn set_reached(&mut self, reached: bool, cx: &mut Context<Self>) {
        if self.reached != reached {
            self.reached = reached;
            cx.notify();
        }
    }

    fn hydrate(&mut self, loaded: Result<Loaded, Error>, cx: &mut Context<Self>) -> bool {
        let loaded = match loaded {
            Ok(loaded) => loaded,
            Err(error) => {
                self.leave_splash(cx);
                self.fail(&error, cx);
                return false;
            }
        };
        let again = !self.workspaces.is_empty();
        let shown: HashMap<String, usize> = self
            .workspaces
            .drain(..)
            .map(|entry| (entry.info.id, entry.shown))
            .collect();
        self.running = loaded
            .workspaces
            .iter()
            .flat_map(|(_, sessions)| sessions)
            .filter(|session| session.running)
            .map(|session| session.id.clone())
            .collect();
        let mut parents: HashSet<String> = self.work.missed_events().into_iter().collect();
        parents.extend(self.open_session(cx).filter(|_| again));
        for session in loaded.workspaces.iter().flat_map(|(_, sessions)| sessions) {
            if self.work.put_child(session) {
                parents.extend(session.parent_id.clone());
            }
        }
        self.workspaces = loaded
            .workspaces
            .into_iter()
            .map(|(info, sessions)| WorkspaceEntry {
                icon: workspace_icon(&info.icon),
                shown: shown.get(&info.id).copied().unwrap_or(SHOWN),
                sessions: sessions.into_iter().filter(listed).collect(),
                info,
            })
            .collect();
        self.loaded = true;
        self.hand_over_order(cx);
        for parent in parents {
            self.read_work(parent, cx);
        }
        for running in self.running.clone() {
            self.read_calls(running, cx);
        }
        self.providers = loaded.providers;
        self.accept_all = loaded.accept_all;
        self.share_models(cx);
        self.attention.set(loaded.permissions, loaded.questions);
        #[cfg(feature = "snapshot")]
        if let (Some(what), Some(session)) = (self.stage.clone(), self.open_session(cx)) {
            for part in what.split('+') {
                self.attention.stage(part, &session);
            }
        }
        self.show_waiting(cx);

        if !again {
            crate::startup::mark("sidebar filled");
            self.drop_missing(cx);
        }
        self.leave_splash(cx);
        let open = self.open_session(cx);
        if self.selected_workspace.is_none()
            && let Some(id) = &open
        {
            self.selected_workspace = self.session(id).map(|session| session.workspace_id.clone());
        }
        let running = open.as_deref().is_some_and(|id| self.running.contains(id));
        self.transcript.update(cx, |transcript, cx| {
            if again {
                transcript.read_again(cx);
            }
            transcript.set_running(running, cx);
        });
        if again && let Some(id) = self.open_session(cx) {
            self.read_queue(id, cx);
        }
        self.share_revert(cx);
        self.read_agents(cx);
        self.refresh_pickers(cx);
        cx.notify();
        true
    }

    /// Lets go of the conversation and the workspace Drift opened on when they were removed since.
    fn drop_missing(&mut self, cx: &mut Context<Self>) {
        let gone = |shell: &Self, id: &String| shell.workspace(id).is_none();
        if self.selected_workspace.as_ref().is_some_and(|id| gone(self, id)) {
            self.selected_workspace = None;
        }
        let kept = self.prefs.session.clone();
        if kept.is_some_and(|id| self.open_session(cx).as_ref() == Some(&id) && self.session(&id).is_none()) {
            self.transcript.update(cx, |transcript, cx| transcript.open(None, cx));
        }
    }

    /// `--stage agents|models|levels`: opens that picker once the catalog is read, so its list can be looked at.
    #[cfg(feature = "snapshot")]
    pub fn stage_picker(&self, window: &mut Window, cx: &mut Context<Self>) {
        let picker = match self.stage.as_deref() {
            Some("agents") => self.agent_picker.clone(),
            Some("models") => self.model_picker.clone(),
            Some("levels") => self.level_picker.clone(),
            _ => return,
        };
        cx.spawn_in(window, async move |_, cx| {
            cx.background_executor().timer(Duration::from_millis(1200)).await;
            picker.update_in(cx, |picker, window, cx| picker.show(window, cx)).ok();
        })
        .detach();
    }

    /// Says what went wrong where the user is looking; the next send clears it.
    pub fn stop_process(&mut self, id: String, cx: &mut Context<Self>) {
        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            if client.stop_process(&id).await.is_err() {
                let said = t("drift.process.stopFailed").to_string();
                this.update(cx, |this, cx| this.fail_with(said, cx)).ok();
            }
        })
        .detach();
    }

    pub fn fail(&mut self, error: &Error, cx: &mut Context<Self>) {
        self.fail_with(error.to_string(), cx);
    }

    pub fn fail_with(&mut self, text: String, cx: &mut Context<Self>) {
        self.notice = Some(Notice { text, error: true });
        cx.notify();
    }

    /// Says something that needs no answer, and takes it back after a moment.
    pub fn inform_briefly(&mut self, text: String, cx: &mut Context<Self>) {
        const SHOWN: Duration = Duration::from_millis(2500);
        self.inform(text.clone(), cx);
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SHOWN).await;
            this.update(cx, |this, cx| {
                if this.notice.as_ref().is_some_and(|notice| notice.text == text) {
                    this.notice = None;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    pub fn inform(&mut self, text: String, cx: &mut Context<Self>) {
        self.notice = Some(Notice { text, error: false });
        cx.notify();
    }

    /// Puts `text` in the composer with the caret `at` bytes in, at its end when `None`, and focuses it.
    pub fn set_draft(&mut self, text: &str, at: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        let before = &text[..at.unwrap_or(text.len()).min(text.len())];
        let line = before.matches('\n').count() as u32;
        let column = before.rsplit('\n').next().unwrap_or_default().chars().count() as u32;
        self.composer.update(cx, |composer, cx| {
            composer.set_value(text.to_string(), window, cx);
            composer.set_cursor_position(Position::new(line, column), window, cx);
        });
        self.slash_edited(cx);
    }

    /// `/theme`: the next base, kept for next time.
    pub fn cycle_theme(&mut self, cx: &mut Context<Self>) {
        let at = color::BASES.iter().position(|base| base.id == self.theme);
        let next = color::BASES[at.map_or(1, |at| (at + 1) % color::BASES.len())].id;
        self.set_theme(next.to_string(), cx);
    }

    /// Draws the window in `base`, kept for next time.
    pub fn set_theme(&mut self, base: String, cx: &mut Context<Self>) {
        self.theme = base.clone();
        self.prefs.update(|prefs| prefs.theme = Some(base));
        self.restyle(cx);
    }

    /// Changes the sizes everything is drawn at.
    pub fn resize(&mut self, change: impl FnOnce(&mut Sizes), cx: &mut Context<Self>) {
        self.prefs.update(|prefs| change(&mut prefs.sizes));
        self.restyle(cx);
    }

    /// Makes the whole interface `by` larger, or the size it started at.
    pub fn zoom(&mut self, by: Option<f32>, cx: &mut Context<Self>) {
        let zoom = by.map_or(1., |by| settled(self.prefs.sizes.zoom + by, ZOOM));
        self.resize(|sizes| sizes.zoom = zoom, cx);
    }

    /// Draws the window in the theme, accent and faces the preferences hold.
    pub fn restyle(&mut self, cx: &mut Context<Self>) {
        crate::i18n::speak(self.prefs.language.as_deref());
        crate::design::type_::set_faces(self.prefs.ui_font.as_deref(), self.prefs.code_font.as_deref());
        crate::design::type_::set_code(self.prefs.code);
        crate::design::set_sizes(self.prefs.sizes);
        color::set_custom(&self.prefs.custom_theme);
        color::apply(&self.theme, self.prefs.accent.as_deref(), cx);
        crate::host::restyled(cx);
        let style = crate::transcript::Transcript::style_now(cx);
        self.transcript
            .update(cx, |transcript, cx| transcript.restyle(style, cx));
        cx.refresh_windows();
    }

    /// Takes on the preferences of the Drift of another computer, `theme` being the base it is drawn in.
    pub fn take_prefs(&mut self, other: &Prefs, theme: String, cx: &mut Context<Self>) {
        let backdrop = self.prefs.backdrop != other.backdrop;
        self.prefs.share(other);
        self.theme = theme;
        self.sidebar_width = crate::arrange::saved_width(self.prefs.sidebar_width);
        self.review_width = crate::review::saved_width(self.prefs.review_width);
        self.browser_width = crate::browser::saved_width(self.prefs.browser_width);
        self.debug_width = crate::debug::saved_width(self.prefs.debug_width);
        let (reasoning, look) = (self.prefs.show_reasoning, self.prefs.look.clone());
        self.transcript.update(cx, |transcript, cx| {
            transcript.set_reasoning(reasoning, cx);
            transcript.set_look(look, cx);
        });
        self.share_voice(cx);
        if backdrop {
            self.read_backdrop(cx);
        }
        self.restyle(cx);
    }

    /// Gives the transcript the catalog's model names, for its footers.
    fn share_models(&self, cx: &mut Context<Self>) {
        let names = self
            .providers
            .iter()
            .flat_map(|provider| {
                let id = &provider.id;
                provider
                    .models
                    .iter()
                    .map(move |(model, info)| (format!("{id}/{model}"), info.name.clone()))
            })
            .collect();
        self.transcript
            .update(cx, |transcript, cx| transcript.set_models(names, cx));
    }

    /// Tells the transcript what the open conversation's record says: where it is undone to, and whether it is a
    /// thread spawned from another, which opens on the instruction it was given.
    fn share_revert(&self, cx: &mut Context<Self>) {
        let open = self.open_session(cx);
        let session = open.and_then(|id| self.session(&id));
        let marker = session
            .and_then(|session| session.revert.as_ref())
            .map(|revert| revert.message_id.clone());
        let sibling = session.is_some_and(|session| session.visibility == Visibility::Sibling);
        let spawned = session.filter(|_| sibling).and_then(|session| {
            let parent = session.parent_id.as_deref()?;
            Some(Spawned {
                created_at: session.created_at,
                copied: session.branch_cutoff.is_some(),
                source: self
                    .session(parent)
                    .map_or_else(String::new, |parent| parent.title.clone()),
            })
        });
        let root = self.workspace_root(cx).map(|root| root.to_string_lossy().into_owned());
        self.transcript.update(cx, |transcript, cx| {
            transcript.look_in(root);
            transcript.set_revert(marker, cx);
            transcript.set_spawned(spawned, cx);
            transcript.set_sibling(sibling, cx);
        });
    }

    /// Undoes the open conversation back to the prompt `message_id`, and puts its text back in the composer.
    pub fn revert(&mut self, undo: &Undo, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self.open_session(cx) else {
            return;
        };
        let client = self.client.clone();
        let (message_id, keep_files, text) = (undo.message_id.clone(), undo.keep_files, undo.text.clone());
        cx.spawn_in(window, async move |this, cx| {
            let undone = client.revert(&session, &message_id, keep_files).await;
            this.update_in(cx, |this, window, cx| this.undone(undone, text, window, cx))
                .ok();
        })
        .detach();
    }

    /// Brings back an undone prompt: the undo moves to the prompt after it, or is redone whole.
    pub fn restore(&mut self, message_id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self.open_session(cx) else {
            return;
        };
        let undone = self.transcript.read(cx).undone();
        let at = undone.iter().position(|(id, _)| id == message_id);
        let after = at
            .and_then(|at| at.checked_sub(1))
            .and_then(|after| undone.get(after))
            .cloned();
        if let Some((message_id, text)) = after {
            let undo = Undo {
                message_id,
                keep_files: false,
                text,
            };
            return self.revert(&undo, window, cx);
        }
        let client = self.client.clone();
        cx.spawn_in(window, async move |this, cx| {
            let redone = client.unrevert(&session).await;
            this.update_in(cx, |this, window, cx| this.undone(redone, String::new(), window, cx))
                .ok();
        })
        .detach();
    }

    /// Takes in what an undo or redo did, and says which files it left as they were.
    fn undone(&mut self, undone: Result<Undone, Error>, text: String, window: &mut Window, cx: &mut Context<Self>) {
        let undone = match undone {
            Ok(undone) => undone,
            Err(error) => return self.fail(&error, cx),
        };
        self.put_session(&undone.session);
        self.share_revert(cx);
        self.set_draft(&text, None, window, cx);
        let left = [
            (&undone.kept, "drift.session.undo.kept.message"),
            (&undone.unattributed, "drift.session.undo.unattributed.message"),
            (&undone.unrecorded, "drift.session.undo.unrecorded.message"),
        ];
        let said: Vec<String> = left
            .into_iter()
            .filter(|(files, _)| !files.is_empty())
            .map(|(files, key)| t_with(key, &[("files", &file_summary(files))]))
            .collect();
        match said.is_empty() {
            true => self.notice = None,
            false => self.inform(said.join(" "), cx),
        }
        cx.notify();
    }

    /// A new conversation with the open one's history through `message_id`, opened if the user is still here.
    pub fn fork(&mut self, message_id: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(source) = self.open_session(cx) {
            self.fork_session(source, message_id, window, cx);
        }
    }

    /// Forks `source` and opens the copy, unless the user has moved to another conversation meanwhile.
    pub fn fork_session(
        &mut self,
        source: String,
        message_id: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let was = self.open_session(cx);
        let client = self.client.clone();
        cx.spawn_in(window, async move |this, cx| {
            let forked = client.fork(&source, message_id.as_deref()).await;
            this.update_in(cx, |this, window, cx| match forked {
                Ok(session) => {
                    this.put_session(&session);
                    if this.open_session(cx) == was {
                        this.open(Some(session.id), window, cx);
                    }
                }
                Err(error) => this.fail(&error, cx),
            })
            .ok();
        })
        .detach();
    }

    /// The catalog's name for a model, else its id.
    pub fn model_name(&self, model: &ModelRef) -> String {
        choice::find(&self.providers, model).map_or_else(|| model.model.clone(), |known| known.name.clone())
    }

    /// What a prompt to `session`, or to a new conversation, would run with now.
    pub fn choice(&self, session: Option<&str>) -> Choice {
        let pick = session.and_then(|id| self.picks.get(id));
        let session = session.and_then(|id| self.session(id));
        Choice::resolve(pick, session, &self.prefs, &self.providers)
    }

    /// Reads the chosen workspace's agents again: its files may have changed since it was last chosen.
    pub fn read_agents(&mut self, cx: &mut Context<Self>) {
        let Some(workspace) = self.selected_workspace.clone() else {
            return;
        };
        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            let config = client.workspace_config(&workspace).await;
            this.update(cx, |this, cx| match config {
                Ok(config) => {
                    this.warn_config(&config, cx);
                    this.agents.insert(workspace.clone(), config.agents);
                    this.commands.insert(workspace, config.commands);
                    this.refresh_pickers(cx);
                }
                Err(error) => this.fail(&error, cx),
            })
            .ok();
        })
        .detach();
    }

    /// Says what is wrong with a workspace's files before a turn there is refused for it.
    fn warn_config(&mut self, config: &WorkspaceConfig, cx: &mut Context<Self>) {
        let unreadable = config
            .problems
            .iter()
            .map(|problem| format!("{}: {problem}", t("drift.config.unreadable")));
        let broken = config.agents.iter().filter_map(|agent| {
            let problem = agent.problem.as_ref()?;
            let title = t_with("drift.config.agentBroken", &[("agent", &agent.name)]);
            Some(format!("{title}: {problem}"))
        });
        let ignored = config
            .warnings
            .iter()
            .map(|warning| format!("{}: {warning}", t("drift.config.ignored")));
        let said: Vec<String> = unreadable.chain(broken).chain(ignored).collect();
        if !said.is_empty() {
            let error = !config.problems.is_empty();
            let text = said.join("\n");
            self.notice = Some(Notice { text, error });
            cx.notify();
        }
    }

    /// No provider is connected, so there is no model to send with.
    pub fn needs_model(&self, open: Option<&str>) -> bool {
        !self.providers.is_empty() && self.choice(open).model.is_none()
    }

    /// Whether a prompt can be written now: there is a workspace for it and a model to answer.
    pub fn writable(&self, cx: &Context<Self>) -> bool {
        let open = self.open_session(cx);
        (open.is_some() || self.selected_workspace.is_some()) && !(self.loaded && self.needs_model(open.as_deref()))
    }

    /// Words what outlives a draw in the language now spoken.
    fn reword(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search.reword(window, cx);
        self.find_bar.reword(window, cx);
        self.attention.reword(window, cx);
        for picker in [&self.agent_picker, &self.model_picker, &self.level_picker] {
            picker.update(cx, |picker, cx| picker.reword(window, cx));
        }
        self.refresh_pickers(cx);
        self.alerts_changed(cx);
        self.reopen_settings(window, cx);
        cx.refresh_windows();
    }

    /// Puts what can be chosen, and what is, into the composer's three pickers.
    pub fn refresh_pickers(&mut self, cx: &mut Context<Self>) {
        let open = self.open_session(cx);
        let now = self.choice(open.as_deref());
        let agents = self
            .selected_workspace
            .as_ref()
            .and_then(|workspace| self.agents.get(workspace))
            .map_or_else(Vec::new, |agents| choice::agent_items(agents));
        let agent = crate::tools::agent_label(&now.agent);
        let hints = [
            (&self.agent_picker, "command.category.agent", "agentPicker"),
            (&self.model_picker, "command.category.model", "modelPicker"),
            (&self.level_picker, "drift.composer.thinkingLevel", "thinkingPicker"),
        ];
        for (picker, words, action) in hints {
            let said = self.hint(words, action);
            picker.update(cx, |picker, cx| picker.say(said, cx));
        }
        self.agent_picker
            .update(cx, |picker, cx| picker.set(agents, Some(now.agent.clone()), agent, cx));

        let models = choice::model_items(&self.providers, &self.prefs);
        let model = now.model.as_ref();
        let (chosen, name) = (model.map(choice::model_id), model.map(|model| self.model_name(model)));
        let mark = model.map(|model| (crate::assets::provider_mark(&model.provider), color::ink_muted()));
        let name = name.unwrap_or_default();
        self.model_picker.update(cx, |picker, cx| {
            picker.set_brief(choice::brief_model(&name).into(), cx);
            picker.set(models, chosen, name, cx);
            picker.set_extras(mark, Vec::new(), cx);
        });

        let model = model.and_then(|model| choice::find(&self.providers, model));
        let levels = choice::level_items(model);
        let level = now.level(&self.providers);
        let label = choice::level_label(&level);
        let (mark, modes) = crate::modes::level_extras(self.ultra_on(open.as_deref()), &level, model);
        self.level_picker.update(cx, |picker, cx| {
            picker.set_brief(choice::brief_level(&level), cx);
            picker.set(levels, Some(level), label, cx);
            picker.set_extras(mark, modes, cx);
        });
    }

    /// Records a pick: for the open conversation until its next prompt carries it, and as this device's choice
    /// for conversations to come.
    fn picked(&mut self, pick: impl Fn(&mut Pick), cx: &mut Context<Self>) {
        if let Some(open) = self.open_session(cx) {
            pick(self.picks.entry(open).or_default());
        }
        self.prefs.update(|prefs| {
            let mut last = Pick::default();
            pick(&mut last);
            prefs.model = last.model.or(prefs.model.take());
            prefs.agent = last.agent.or(prefs.agent.take());
            prefs.variant = last.variant.or(prefs.variant.take());
        });
        self.refresh_pickers(cx);
        cx.notify();
    }

    /// Takes the agent `by` places on from the one the composer shows.
    pub fn cycle_agent(&mut self, by: isize, cx: &mut Context<Self>) {
        let offered = self.selected_workspace.as_ref().and_then(|id| self.agents.get(id));
        let offered = offered.map_or_else(Vec::new, |agents| choice::agent_items(agents));
        if offered.len() < 2 {
            return;
        }
        let now = self.choice(self.open_session(cx).as_deref()).agent;
        let at = offered.iter().position(|agent| agent.id == now);
        let next = at.map_or(0, |at| (at as isize + by).rem_euclid(offered.len() as isize) as usize);
        self.pick_agent(&offered[next].id, cx);
    }

    fn pick_agent(&mut self, id: &str, cx: &mut Context<Self>) {
        self.picked(|pick| pick.agent = Some(id.to_string()), cx);
    }

    fn pick_model(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(model) = choice::model_ref(id) else {
            return;
        };
        self.picked(|pick| pick.model = Some(model.clone()), cx);
        if std::mem::take(&mut self.retry_switch) && self.transcript.read(cx).retrying() {
            self.switch_retry(model, cx);
        }
    }

    /// Moves the open conversation's turn, waiting to retry, onto `model` at the level the composer now shows.
    fn switch_retry(&mut self, model: ModelRef, cx: &mut Context<Self>) {
        let Some(session_id) = self.open_session(cx) else {
            return;
        };
        let level = self.choice(Some(&session_id)).sendable_level(&self.providers);
        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            if let Err(error) = client.switch_retry_model(&session_id, model, level).await {
                this.update(cx, |this, cx| this.fail(&error, cx)).ok();
            }
        })
        .detach();
    }

    pub fn pick_level(&mut self, id: &str, cx: &mut Context<Self>) {
        let level = Some(id.to_string()).filter(|id| id != choice::DEFAULT_LEVEL);
        self.picked(|pick| pick.variant = Some(level.clone()), cx);
    }

    fn on_event(&mut self, event: Event, cx: &mut Context<Self>) {
        self.alert_to(&event, cx);
        self.work.note(&event);
        if let Event::PartCreated { part } | Event::PartUpdated { part } = &event
            && matches!(part.part, Part::ToolCall { .. })
        {
            self.share_progress(part, cx);
        }
        if self.work.apply(&event) {
            self.share_change(&event, cx);
            return cx.notify();
        }
        if self.attention.apply(&event) {
            if let Event::PermissionReplied { session_id, .. } | Event::QuestionReplied { session_id, .. } = &event
                && self.attention.waiting(session_id).is_none()
            {
                crate::host::unnotify(&self.host, session_id, cx);
            }
            self.show_waiting(cx);
            return cx.notify();
        }
        if self.apply_provider_event(&event, cx) {
            return;
        }
        match &event {
            Event::SessionCreated { session } | Event::SessionUpdated { session } => {
                self.put_session(session);
                if self.open_session(cx).as_deref() == Some(session.id.as_str()) {
                    self.share_revert(cx);
                    self.refresh_pickers(cx);
                }
            }
            Event::CatalogUpdated {} => return self.read_providers(cx),
            Event::BrowserUpdated { browser } => return self.put_browser(browser.clone(), cx),
            Event::QueueUpdated { session_id, queued } => self.queue.put(session_id, queued.clone()),
            Event::SessionDeleted { session_id } => {
                for entry in &mut self.workspaces {
                    entry.sessions.retain(|session| session.id != *session_id);
                }
                self.work.drop_session(session_id);
                self.drafts.forget(session_id);
            }
            Event::SessionStatusChanged { session_id, status } => {
                let running = *status == SessionStatus::Running;
                let ended = !running && self.running.remove(session_id);
                if running {
                    self.running.insert(session_id.clone());
                }
                self.transcript.update(cx, |transcript, cx| {
                    if transcript.session_id() == Some(session_id.as_str()) {
                        transcript.set_running(running, cx);
                    }
                });
                if ended {
                    self.read_finished(session_id, cx);
                }
            }
            Event::WorkspaceUpdated { workspace } => {
                if let Some(entry) = self.workspaces.iter_mut().find(|entry| entry.info.id == workspace.id) {
                    entry.icon = workspace_icon(&workspace.icon);
                    entry.info = workspace.clone();
                }
            }
            Event::WorkspaceRemoved { workspace_id } => {
                self.workspaces.retain(|entry| entry.info.id != *workspace_id);
                if self.selected_workspace.as_deref() == Some(workspace_id.as_str()) {
                    self.selected_workspace = None;
                    self.transcript.update(cx, |transcript, cx| transcript.open(None, cx));
                }
            }
            Event::WorkspacesReordered { order } => self.arrange(order),
            Event::WorkspaceCreated { workspace } => self.put_workspace(workspace),
            Event::McpUpdated { server } => self.mcp_changed(&server.server.name, Some(server)),
            Event::McpRemoved { name } => self.mcp_changed(name, None),
            _ => {
                self.transcript
                    .update(cx, |transcript, cx| transcript.apply(&event, cx));
                return;
            }
        }
        cx.notify();
    }

    /// Tells the transcript which calls wait for the user's leave.
    fn show_waiting(&self, cx: &mut Context<Self>) {
        let calls = self
            .attention
            .permissions
            .iter()
            .map(|request| request.call_id.clone())
            .collect();
        self.transcript
            .update(cx, |transcript, cx| transcript.set_waiting(calls, cx));
    }

    pub fn put_providers(&mut self, providers: Vec<ProviderStatus>, cx: &mut Context<Self>) {
        self.providers = providers;
        self.share_models(cx);
        self.refresh_pickers(cx);
        cx.notify();
    }

    /// Reads the providers and their models again after the engine says the catalog changed.
    fn read_providers(&mut self, cx: &mut Context<Self>) {
        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            let providers = client.providers().await;
            this.update(cx, |this, cx| match providers {
                Ok(providers) => this.put_providers(providers, cx),
                Err(error) => this.fail(&error, cx),
            })
            .ok();
        })
        .detach();
    }

    pub fn put_session(&mut self, session: &Session) {
        for entry in &mut self.workspaces {
            entry.sessions.retain(|known| known.id != session.id);
        }
        if self.work.put_child(session) || !listed(session) {
            return;
        }
        let Some(entry) = self
            .workspaces
            .iter_mut()
            .find(|entry| entry.info.id == session.workspace_id)
        else {
            return;
        };
        entry.sessions.push(session.clone());
        entry
            .sessions
            .sort_by_key(|session| std::cmp::Reverse(session.updated_at));
    }

    /// Lists a workspace at the top of the sidebar, unless it is already listed.
    pub fn put_workspace(&mut self, workspace: &Workspace) {
        if self.workspace(&workspace.id).is_none() {
            let entry = WorkspaceEntry {
                info: workspace.clone(),
                icon: workspace_icon(&workspace.icon),
                sessions: Vec::new(),
                shown: SHOWN,
            };
            self.workspaces.insert(0, entry);
        }
    }

    pub fn workspace(&self, id: &str) -> Option<&WorkspaceEntry> {
        self.workspaces.iter().find(|entry| entry.info.id == id)
    }

    pub fn selected_workspace_name(&self) -> Option<String> {
        self.workspace(self.selected_workspace.as_deref()?)
            .map(|entry| entry.info.name.clone())
    }

    pub fn open_session(&self, cx: &Context<Self>) -> Option<String> {
        self.transcript.read(cx).session_id().map(str::to_string)
    }

    pub fn session(&self, id: &str) -> Option<&Session> {
        self.workspaces
            .iter()
            .flat_map(|entry| &entry.sessions)
            .find(|session| session.id == id)
            .or_else(|| self.work.child(id))
    }

    pub fn open(&mut self, id: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let before = self.selected_workspace.clone();
        if let Some(workspace) = id.as_deref().and_then(|id| self.session(id)) {
            self.selected_workspace = Some(workspace.workspace_id.clone());
        }
        let running = id.as_deref().is_some_and(|id| self.running.contains(id));
        if let Some(id) = &id {
            crate::host::unnotify(&self.host, id, cx);
            self.visits.visit(id, self.selected_workspace.as_deref());
            self.read_queue(id.clone(), cx);
            self.read_work(id.clone(), cx);
            self.read_browser(id.clone(), cx);
        }
        if id.is_some() {
            self.drawer.show(false);
        }
        if id.is_none() {
            self.line = crate::empty::line();
        }
        let workspace = self.selected_workspace.clone();
        self.prefs.update(|prefs| {
            prefs.session.clone_from(&id);
            prefs.workspace = workspace;
        });
        self.transcript.update(cx, |transcript, cx| {
            transcript.open(id, cx);
            transcript.set_running(running, cx);
        });
        self.switch_draft(window, cx);
        self.share_revert(cx);
        self.undone_open = false;
        self.rest(window, cx);
        if self.selected_workspace != before {
            self.read_agents(cx);
        }
        self.refresh_pickers(cx);
        if !self.drawer.open() {
            self.put_shared(window, cx);
        }
        cx.notify();
    }

    /// Leaves the keyboard in the composer, or puts it away where it would come up over what is there to be read.
    pub fn rest(&self, window: &mut Window, cx: &mut Context<Self>) {
        match crate::design::touch() {
            true => window.blur(cx),
            false => self.composer.update(cx, |composer, cx| composer.focus(window, cx)),
        }
    }

    /// A workspace with no conversation open: the composer starts a new one there.
    pub fn new_chat(&mut self, workspace_id: String, window: &mut Window, cx: &mut Context<Self>) {
        let changed = self.selected_workspace.as_deref() != Some(workspace_id.as_str());
        self.selected_workspace = Some(workspace_id);
        self.open(None, window, cx);
        self.drawer.show(false);
        self.put_shared(window, cx);
        if changed {
            self.read_agents(cx);
        }
    }

    /// Lists `more` further conversations of a workspace, or with `None` goes back to the first few.
    pub fn show(&mut self, workspace_id: &str, more: Option<usize>, cx: &mut Context<Self>) {
        if let Some(entry) = self.workspaces.iter_mut().find(|entry| entry.info.id == workspace_id) {
            entry.shown = more.map_or(SHOWN, |more| entry.shown + more);
            cx.notify();
        }
    }

    pub fn toggle_collapsed(&mut self, workspace_id: &str, cx: &mut Context<Self>) {
        self.prefs.update(|prefs| {
            if !prefs.collapsed.remove(workspace_id) {
                prefs.collapsed.insert(workspace_id.to_string());
            }
        });
        cx.notify();
    }

    /// Archives a conversation; the engine's word that it is archived takes it off the list.
    pub fn archive(&mut self, session_id: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.open_session(cx).as_deref() == Some(session_id.as_str()) {
            self.open(None, window, cx);
        }
        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            if let Err(error) = client.archive(&session_id, true).await {
                this.update(cx, |this, cx| this.fail(&error, cx)).ok();
            }
        })
        .detach();
    }

    /// Asks for a folder and adds it as a workspace, named after the folder.
    pub fn add_workspace(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.choose_folder(
            |shell, folder, window, cx| {
                let client = shell.client.clone();
                let name = crate::links::name(&folder).to_string();
                cx.spawn_in(window, async move |this, cx| {
                    let added = client.add_workspace(folder, name).await;
                    this.update_in(cx, |this, window, cx| match added {
                        Ok(workspace) => this.new_chat(workspace.id, window, cx),
                        Err(error) => this.fail(&error, cx),
                    })
                    .ok();
                })
                .detach();
            },
            window,
            cx,
        );
    }

    /// Sends what is typed to the open conversation, or to a new one in the chosen workspace.
    pub fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.mention_accept(window, cx) || self.slash_accept(window, cx) {
            return;
        }
        self.send_as(false, window, cx);
    }

    /// Sends the draft; `queue` puts it behind the running turn instead of steering it.
    pub fn send_as(&mut self, queue: bool, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.composer.read(cx).value().trim().to_string();
        let open = self.open_session(cx);
        if self.needs_model(open.as_deref()) {
            return self.open_settings(crate::settings::Section::Providers, window, cx);
        }
        let workspace = self.selected_workspace.clone();
        let nothing = text.is_empty() && self.attachments.is_empty() && self.comments.is_empty();
        if nothing || (open.is_none() && workspace.is_none()) {
            return;
        }
        if let Some(why) = self.too_large(&text) {
            return self.fail_with(why, cx);
        }
        self.stop_dictation(window, cx);
        self.stop_reading(cx);
        self.remember_sent(&text);
        self.composer
            .update(cx, |composer, cx| composer.set_value("", window, cx));
        self.notice = None;
        if let Some(id) = open {
            let way = if queue { Way::Queued } else { Way::Now };
            return self.submit(id, (text, way), window, cx);
        }

        let client = self.client.clone();
        let draft = self.drafts.at().to_string();
        let first = self.choice(None);
        let ultra = self.ultra_next;
        let in_worktree = self.sending.in_worktree;
        let account = self.take_draft_account(first.model.as_ref().map(|model| model.provider.as_str()));
        cx.spawn_in(window, async move |this, cx| {
            let created = match workspace {
                Some(workspace) => {
                    client
                        .create_session(&workspace, first.model.clone(), Some(first.agent.clone()))
                        .await
                }
                None => return,
            };
            let created = match (created, ultra) {
                (Ok(session), true) => client.set_ultra(&session.id, true).await,
                (created, _) => created,
            };
            let created = match (created, account) {
                (Ok(session), Some(account)) => client.set_account(&session.id, Some(account)).await,
                (created, _) => created,
            };
            this.update_in(cx, |this, window, cx| match created {
                Ok(session) => {
                    // The new conversation starts with what the composer showed, whatever is picked next.
                    let seeded = Pick {
                        model: first.model,
                        agent: Some(first.agent),
                        variant: first.variant,
                    };
                    this.picks.insert(session.id.clone(), seeded);
                    this.ultra_next = false;
                    this.sending.in_worktree = false;
                    this.put_session(&session);
                    this.drafts.adopt(&draft, &session.id);
                    this.voice.moved(&draft, &session.id);
                    this.open(Some(session.id.clone()), window, cx);
                    let way = if in_worktree { Way::InWorktree } else { Way::Now };
                    this.submit(session.id, (text, way), window, cx);
                }
                Err(error) => {
                    let back = |now: &str| crate::drafts::rejoined(&text, now);
                    this.edit_draft(&draft, back, window, cx);
                    this.fail(&error, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    /// Starts a turn with `text`, or steers the running one; a refusal is said, and the prompt goes back in the box.
    fn submit(&mut self, session_id: String, (text, way): (String, Way), window: &mut Window, cx: &mut Context<Self>) {
        let client = self.client.clone();
        let now = self.choice(Some(&session_id));
        let agent = now.sendable_agent(self.session(&session_id));
        let draft = self.take_draft(text);
        let prompt = Prompt {
            parts: self.draft_parts(&draft),
            variant: now.sendable_level(&self.providers),
            model: now.model,
            agent,
            worktree: way == Way::InWorktree,
            ..Default::default()
        };
        let prompt = self.drafts.name(&session_id, prompt);
        self.failed.remove(&session_id);
        cx.spawn_in(window, async move |this, cx| {
            let sent = match way {
                Way::Queued => client.queue(&session_id, &prompt).await.map(drop),
                Way::Now | Way::InWorktree => client.submit(&session_id, &prompt).await.map(drop),
            };
            if let Err(error) = sent {
                this.update_in(cx, |this, window, cx| {
                    this.alert_unsent(&session_id, error.to_string(), cx);
                    if !matches!(error, Error::Refused { .. }) {
                        this.drafts.went_unanswered(&session_id, prompt);
                    }
                    this.give_back(&session_id, draft, window, cx);
                    this.failed.insert(session_id);
                    this.fail(&error, cx);
                })
                .ok();
            }
        })
        .detach();
    }

    /// Carries on after a refusal on the model the provider suggested, as the agent the composer shows.
    fn retry_on(&mut self, model: ModelRef, cx: &mut Context<Self>) {
        let Some(session_id) = self.open_session(cx) else {
            return;
        };
        let now = self.choice(Some(&session_id));
        let prompt = Prompt {
            parts: vec![Part::Text {
                text: t("drift.refusal.retryPrompt").into(),
            }],
            model: Some(model),
            agent: now.sendable_agent(self.session(&session_id)),
            ..Default::default()
        };
        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            if let Err(error) = client.submit(&session_id, &prompt).await {
                this.update(cx, |this, cx| this.fail(&error, cx)).ok();
            }
        })
        .detach();
    }

    /// Saves a file sent with a prompt where the user says.
    fn save_sent(&mut self, name: &str, url: &str, cx: &mut Context<Self>) {
        use base64::Engine as _;
        let coder = base64::engine::general_purpose::STANDARD;
        let encoded = url.split_once(";base64,").map(|(_, data)| coder.decode(data));
        let Some(Ok(bytes)) = encoded else {
            return self.fail_with(t("drift.preview.unavailable").into(), cx);
        };
        self.save_bytes(name, Task::ready(Some(bytes)), cx);
    }

    /// Opens audio or video sent with a prompt: the file itself where it is on this computer, else a copy saved here.
    fn open_media(&mut self, media: &crate::transcript::Pressed, cx: &mut Context<Self>) {
        let path = match crate::links::classify(&media.url) {
            crate::links::Link::File { path, .. } if !self.host.elsewhere() => Some(path),
            _ => None,
        };
        if let Some(path) = path.filter(|path| std::path::Path::new(path).is_file()) {
            return self.open_file(&path, None, cx);
        }
        let Some(hash) = media.hash.clone() else {
            return self.fail_with(t("drift.files.elsewhere").into(), cx);
        };
        let client = self.client.clone();
        let read = cx.background_executor().spawn(async move {
            let blob = client.blob(&hash).await.ok()?;
            crate::transcript::decoded(&blob.data)
        });
        self.save_bytes(&media.name, read, cx);
    }

    /// Asks where to save a file called `name`, and saves what is read of it.
    fn save_bytes(&mut self, name: &str, read: Task<Option<Vec<u8>>>, cx: &mut Context<Self>) {
        let place = crate::host::files::place(name, cx);
        cx.spawn(async move |this, cx| {
            let Some(place) = place.await else {
                return;
            };
            let Some(bytes) = read.await else {
                let failed = |this: &mut Self, cx: &mut Context<Self>| {
                    this.fail_with(t("drift.preview.unavailable").into(), cx);
                };
                this.update(cx, failed).ok();
                return;
            };
            let written = place.write(&bytes);
            this.update(cx, |this, cx| match written {
                Ok(path) => this.inform_briefly(t_with("drift.backup.saved", &[("path", &path)]), cx),
                Err(why) => this.fail_with(why, cx),
            })
            .ok();
        })
        .detach();
    }

    /// Opens a file a call named, a relative one from the open conversation's workspace.
    pub fn open_file(&mut self, path: &str, line: Option<u32>, cx: &mut Context<Self>) {
        let root = self
            .open_session(cx)
            .and_then(|id| self.session(&id).map(|session| session.workspace_id.clone()))
            .and_then(|workspace| self.workspaces.iter().find(|entry| entry.info.id == workspace))
            .map(|entry| std::path::PathBuf::from(&entry.info.path));
        let resolved = match (crate::links::whole(path), root) {
            (false, Some(root)) => root.join(path).to_string_lossy().into_owned(),
            _ => path.to_string(),
        };
        let opened = match self.host.elsewhere() {
            true => Err(t("drift.files.elsewhere").into()),
            false => crate::host::editor::open_file(&resolved, line, cx),
        };
        if let Err(error) = opened {
            self.fail_with(error, cx);
        }
    }

    /// Sends `text` alone to the open conversation as the composer's choice, behind its turn when one runs.
    pub fn send_text(&mut self, text: String, cx: &mut Context<Self>) {
        let Some(session_id) = self.open_session(cx) else {
            return;
        };
        let now = self.choice(Some(&session_id));
        let agent = now.sendable_agent(self.session(&session_id));
        let prompt = Prompt {
            parts: vec![Part::Text { text }],
            variant: now.sendable_level(&self.providers),
            model: now.model,
            agent,
            ..Default::default()
        };
        let queue = self.running.contains(&session_id);
        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            let sent = match queue {
                true => client.queue(&session_id, &prompt).await.map(drop),
                false => client.submit(&session_id, &prompt).await.map(drop),
            };
            if let Err(error) = sent {
                this.update(cx, |this, cx| this.fail(&error, cx)).ok();
            }
        })
        .detach();
    }

    /// Undoes the compaction prompt before a summary that failed, then compacts again on what the composer shows.
    fn retry_compaction(&mut self, boundary: String, cx: &mut Context<Self>) {
        let Some(session_id) = self.open_session(cx) else {
            return;
        };
        let choice = self.compaction_choice(&session_id);
        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            let again = async {
                client.revert(&session_id, &boundary, true).await?;
                client.compact(&session_id, &choice).await
            };
            if let Err(error) = again.await {
                this.update(cx, |this, cx| this.fail(&error, cx)).ok();
            }
        })
        .detach();
    }

    /// Ctrl+C in the composer with nothing selected copies the message the keyboard is on.
    fn copy_ringed(&mut self, _: &Copy, window: &mut Window, cx: &mut Context<Self>) {
        let composer = self.composer.read(cx);
        if !composer.focus_handle(cx).is_focused(window) || !composer.selected_value().is_empty() {
            return;
        }
        if let Some(text) = self.transcript.read(cx).ringed_text() {
            cx.stop_propagation();
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    /// Stops the open conversation's turn; the workers and commands it started run on.
    pub fn stop(&mut self, cx: &mut Context<Self>) {
        self.stop_with(true, cx);
    }

    /// Stops the workers and commands the open conversation left running.
    pub fn stop_work(&mut self, cx: &mut Context<Self>) {
        self.stop_with(false, cx);
    }

    fn stop_with(&mut self, turn_only: bool, cx: &mut Context<Self>) {
        self.stop_reading(cx);
        let Some(id) = self.open_session(cx) else {
            return;
        };
        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            let stopped = match turn_only {
                true => client.stop_turn(&id).await,
                false => client.abort(&id).await,
            };
            if let Err(error) = stopped {
                this.update(cx, |this, cx| this.fail(&error, cx)).ok();
            }
        })
        .detach();
    }

    /// The open conversation's title: double-click to rename it there.
    pub fn header_title(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let open = self.open_session(cx)?;
        let title = self.session(&open)?.title.clone();
        if self.menus.in_header && self.menus.renaming.as_deref() == Some(open.as_str()) {
            let field = div()
                .w(px(400.))
                .max_w_full()
                .rounded(corner_px(6.))
                .bg(color::raised())
                .px(px(8.))
                .text_size(text_px(14.))
                .capture_action(cx.listener(|shell, _: &Escape, _, cx| {
                    cx.stop_propagation();
                    shell.finish_rename(false, cx);
                }))
                .child(Input::new(&self.menus.rename).appearance(false));
            return Some(field.into_any_element());
        }
        let title = match title.is_empty() {
            true => t("drift.thread.untitled").to_string(),
            false => title,
        };
        let shown = div()
            .id("header-title")
            .min_w_0()
            .max_w(px(560.))
            .truncate()
            .text_size(text_px(if crate::design::slim() { 16. } else { 14. }))
            .text_color(color::ink())
            .on_click(cx.listener(|shell, event: &ClickEvent, window, cx| {
                if event.click_count() == 2 {
                    shell.rename_in_header(window, cx);
                }
            }))
            .child(title);
        Some(control::hinted(shown, t("drift.thread.renameHint")).into_any_element())
    }

    /// The sidebar at its width, or on its way in or out of the window's left edge.
    fn render_sidebar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (shown, moving) = (!self.prefs.sidebar_hidden, self.sidebar_moving.is_some());
        if !shown && !moving {
            return None;
        }
        let full = px(self.sidebar_width);
        let sidebar = within(Area::Sidebar, || crate::sidebar::render(self, cx).into_any_element());
        let frame = div()
            .flex()
            .flex_shrink_0()
            .justify_end()
            .h_full()
            .when(moving, |frame| frame.overflow_hidden())
            .child(sidebar);
        let from = moving.then_some(!shown);
        let frame = motion::switch(frame, "sidebar-slide", (from, shown), move |frame, at| {
            frame.w(full * at)
        });
        Some(frame.into_any_element())
    }

    /// Ends a scroll by the middle button.
    pub fn rest_wheel(&self, cx: &mut Context<Self>) {
        self.wheel.update(cx, |wheel, cx| wheel.stop(cx));
    }

    /// Whether the header leaves the column of messages free between its title and its tools, so that they can scroll
    /// up under it.
    fn header_clear(&self) -> bool {
        let [title, tools, whole] = self.header_widths.get();
        let beside = (whole - px(crate::transcript::COLUMN)) / 2. - px(HEADER_AWAY);
        let panels = self.review.is_some() || self.browser_open() || self.debug.is_some();
        !panels && beside > title && beside > tools
    }

    /// Notes how wide a part of the header is, and draws again when that changes what the header leaves free.
    fn header_measure(&self, part: usize, cx: &Context<Self>) -> impl IntoElement + use<> {
        let shell = cx.weak_entity();
        let measure = move |bounds: Bounds<Pixels>, _: &mut Window, cx: &mut App| {
            let changed = shell.read_with(cx, |shell, _| {
                let (before, mut widths) = (shell.header_clear(), shell.header_widths.get());
                widths[part] = bounds.size.width;
                shell.header_widths.set(widths);
                shell.header_clear() != before
            });
            if changed.unwrap_or(false) {
                let shell = shell.clone();
                cx.defer(move |cx| shell.update(cx, |_, cx| cx.notify()).unwrap_or(()));
            }
        };
        canvas(measure, |_, (), _, _| {}).absolute().size_full()
    }

    /// The review panel and the browser, in the accent while they are open.
    fn panel_buttons(&self, cx: &mut Context<Self>) -> impl Iterator<Item = AnyElement> + use<> {
        let review = control::hinted(
            header_icon("header-review", "icons/file-diff.svg", self.review.is_some()),
            self.hint("drift.review.open", "toggleReview"),
        )
        .on_click(cx.listener(|shell, _, _, cx| shell.toggle_review(cx)));
        let browser = self.open_session(cx).map(|id| {
            let words = match (self.browses(&id), self.browser_open()) {
                (false, _) => "drift.browser.open",
                (true, true) => "drift.browser.hide",
                (true, false) => "drift.browser.show",
            };
            control::hinted(
                header_icon("header-browser", "icons/globe.svg", self.browser_open()),
                self.hint(words, "toggleBrowser"),
            )
            .on_click(cx.listener(|shell, _, _, cx| shell.toggle_browser(cx)))
        });
        [Some(review), browser]
            .into_iter()
            .flatten()
            .map(IntoElement::into_any_element)
    }

    /// Before the title, the way back to the thread this one came from.
    fn header_back(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let parent = self.session(&self.open_session(cx)?)?.parent_id.clone()?;
        let button = header_icon("header-parent", "icons/arrow-up.svg", false).ml_0();
        let button = control::hinted(button, t("drift.thread.backToParent"))
            .on_click(cx.listener(move |shell, _, window, cx| shell.open(Some(parent.clone()), window, cx)));
        Some(button.into_any_element())
    }

    /// After the title, the branch of the worktree the thread works in.
    fn header_branch(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let name = self.session(&self.open_session(cx)?)?.worktree.clone()?;
        let badge = div()
            .id("header-branch")
            .flex()
            .min_w_0()
            .items_center()
            .gap(px(4.))
            .ml(px(8.))
            .px(px(6.))
            .py(px(2.))
            .rounded(corner_px(6.))
            .border_1()
            .border_color(color::edge())
            .text_size(text_px(12.))
            .text_color(color::ink_muted())
            .child(
                svg()
                    .path("icons/git-branch.svg")
                    .size(icon_px(12.))
                    .flex_shrink_0()
                    .text_color(color::ink_muted()),
            )
            .child(div().min_w_0().truncate().child(format!("drift/{name}")));
        Some(control::hinted(badge, t("drift.worktree.branch")).into_any_element())
    }

    fn render_header(&self, clear: bool, window: &Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let title = self.header_title(cx);
        let sidebar = self.prefs.sidebar_hidden.then(|| {
            control::hinted(
                header_icon("header-sidebar", "icons/panel-left.svg", false),
                self.hint("drift.mobile.openNavigation", "toggleSidebar"),
            )
            .on_click(cx.listener(|shell, _, window, cx| shell.toggle_sidebar(window, cx)))
        });
        let tools = div()
            .relative()
            .flex()
            .flex_shrink_0()
            .items_center()
            .h_full()
            .child(self.header_measure(1, cx))
            .children(self.render_find(cx))
            .children(self.render_update(cx))
            .children(self.panel_buttons(cx))
            .children(crate::meter::render(self, cx))
            .child(div().w(px(8.)))
            .children(
                crate::host::FRAMELESS
                    .then(|| crate::caption::buttons(window))
                    .into_iter()
                    .flatten(),
            );
        let header = div()
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .flex()
            .items_center()
            .h(px(HEADER))
            .border_b_1()
            .child(self.header_measure(2, cx))
            .child(
                div()
                    .relative()
                    .flex()
                    .min_w_0()
                    .items_center()
                    .pl(px(16.))
                    .child(self.header_measure(0, cx))
                    .children(sidebar)
                    .children(self.header_back(cx))
                    .children(title)
                    .children(self.header_branch(cx)),
            )
            .child(
                div()
                    .id("header-drag")
                    .flex_1()
                    .h_full()
                    .window_control_area(WindowControlArea::Drag),
            )
            .child(tools);
        motion::switch(header, "header-line", (None, !clear), |header, at| {
            header.border_color(color::edge_soft().opacity(at))
        })
    }
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let open = self.open_session(cx).is_some();
        self.dropping &= cx.has_active_drag();
        self.sync_browser(window, cx);
        if std::mem::take(&mut self.modal.closed) && self.modal.open.is_none() {
            cx.defer_in(window, |shell, window, cx| shell.rest(window, cx));
        }
        if self.spoken != crate::i18n::spoken().id {
            self.spoken = crate::i18n::spoken().id;
            cx.defer_in(window, |shell, window, cx| shell.reword(window, cx));
        }
        let slim = crate::phone::measure(window);
        // A menu takes the keyboard only once it is drawn.
        cx.defer_in(window, |shell, window, cx| {
            crate::host::follow_back(shell.deep(window, cx), window, cx);
        });
        let behind = self.behind(slim, cx);
        crate::host::surround(behind);
        self.follow_keyboard(window, cx);
        let edges = crate::phone::edges(window);
        let clear = !slim && self.header_clear();
        if self.transcript.read(cx).under_header != (clear && open) {
            self.transcript
                .update(cx, |transcript, cx| transcript.reach_up(clear && open, cx));
        }
        let chat = div()
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .h_full()
            .bg(color::bg())
            .children(self.render_backdrop())
            .children((slim && !self.paneled()).then(|| self.render_phone_header(cx)))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .when(!slim && !(clear && open), |body| body.pt(px(HEADER)))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .flex_basis(px(CHAT))
                            .min_w_0()
                            .relative()
                            .child(match open {
                                true => div()
                                    .absolute()
                                    .inset_0()
                                    .child(self.transcript.clone())
                                    .into_any_element(),
                                false => crate::empty::render(self, cx),
                            })
                            .children(open.then(|| div().flex_1()))
                            .child(crate::composer::render(self, window, cx)),
                    )
                    .children(self.render_debug(cx))
                    .children(self.render_browser(window, cx))
                    .children(self.render_review(cx)),
            )
            .children((!slim).then(|| self.render_header(clear, window, cx)));

        let root = div()
            .relative()
            .flex()
            .size_full()
            .pt(edges.top)
            .pr(edges.right)
            .pb(edges.bottom)
            .pl(edges.left)
            .font_family(type_::ui_font())
            .text_color(color::ink())
            .bg(behind)
            .on_drag_move(cx.listener(|shell, _: &DragMoveEvent<ExternalPaths>, _, cx| {
                if !shell.dropping {
                    shell.dropping = true;
                    cx.notify();
                }
            }))
            .on_drop(cx.listener(|shell, paths: &ExternalPaths, _, cx| {
                shell.dropping = false;
                shell.attach_paths(paths.paths().to_vec(), cx)
            }))
            .capture_action(cx.listener(|shell, _: &Escape, _, cx| {
                if shell.transcript.update(cx, |transcript, cx| transcript.let_go(cx)) {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(Self::copy_ringed))
            .capture_key_down(cx.listener(|shell, _, _, cx| shell.rest_wheel(cx)))
            .on_key_down(cx.listener(|shell, event: &KeyDownEvent, window, cx| {
                if shell.run_keybind(&event.keystroke, window, cx) {
                    cx.stop_propagation();
                }
            }));
        crate::arrange::follow_resize(root, cx)
            .child(crate::wheel::first(&self.wheel))
            .children(slim.then(|| Self::hear_drawer(cx)))
            .children((!slim).then(|| self.render_sidebar(cx)).flatten())
            .child(chat)
            .children(slim.then(|| self.render_drawer(window, cx)).flatten())
            .children(crate::modal::render(self, window, cx))
            .children(self.render_preview(cx))
            .children(self.render_lightbox())
            .children(self.render_request(cx))
            .children(self.render_splash(window))
            .child(self.wheel.clone())
    }
}

/// A button of the header, in the accent while what it shows is open.
pub fn header_icon(id: &'static str, path: &'static str, open: bool) -> gpui_kit::Stateful<gpui_kit::Div> {
    div()
        .id(id)
        .cursor_pointer()
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .size(px(28.))
        .ml(px(8.))
        .rounded(corner_px(6.))
        .hover(|button| button.bg(color::hover()))
        .child(svg().path(path).size(icon_px(14.)).text_color(match open {
            true => color::accent(),
            false => color::ink_faint(),
        }))
}

/// The first few file names of a list, and how many more there are.
fn file_summary(paths: &[String]) -> String {
    const NAMED: usize = 3;
    let names = paths
        .iter()
        .take(NAMED)
        .map(String::as_str)
        .collect::<Vec<_>>()
        .join(", ");
    match paths.len() > NAMED {
        true => t_with(
            "drift.session.undo.more",
            &[("names", &names), ("count", &(paths.len() - NAMED).to_string())],
        ),
        false => names,
    }
}

/// The conversations the sidebar lists: the user's own that are not archived, never a subagent's transcript.
fn listed(session: &Session) -> bool {
    session.visibility == Visibility::Sibling && session.archived_at.is_none()
}

/// A workspace's own icon from its `data:` URL, when it has one.
pub(crate) fn workspace_icon(icon: &str) -> Option<Arc<Image>> {
    use base64::Engine as _;
    let (head, data) = icon.strip_prefix("data:")?.split_once(',')?;
    let format = match head.split(';').next()? {
        "image/png" => ImageFormat::Png,
        "image/webp" => ImageFormat::Webp,
        "image/jpeg" => ImageFormat::Jpeg,
        "image/svg+xml" => ImageFormat::Svg,
        "image/gif" => ImageFormat::Gif,
        _ => return None,
    };
    let bytes = base64::engine::general_purpose::STANDARD.decode(data).ok()?;
    Some(Arc::new(Image::from_bytes(format, bytes)))
}

/// `--snapshot`: draws the window offscreen to a PNG once the conversation has loaded, then quits.
#[cfg(feature = "snapshot")]
fn snapshot(path: std::path::PathBuf, wait: u64, window: &mut Window, cx: &mut Context<Shell>) {
    /// A window that never shows is drawn only when asked, and lists and icons settle over a few frames.
    const FRAME: Duration = Duration::from_millis(150);

    cx.spawn_in(window, async move |_, cx| {
        let mut drawn = None;
        for _ in 0..(wait * 1000).div_ceil(FRAME.as_millis() as u64).max(1) {
            cx.background_executor().timer(FRAME).await;
            drawn = cx
                .update(|window, cx| {
                    window.refresh();
                    window.draw(cx).clear(cx);
                    window.render_to_image()
                })
                .ok();
        }
        match drawn {
            Some(Ok(image)) => match image.save(&path) {
                Ok(()) => println!("snapshot {}", path.display()),
                Err(error) => eprintln!("drift-gpui: snapshot: {error}"),
            },
            Some(Err(error)) => eprintln!("drift-gpui: snapshot: {error}"),
            None => {}
        }
        cx.update(|_, cx| cx.quit()).ok();
    })
    .detach();
}

#[cfg(not(feature = "snapshot"))]
fn snapshot(_: std::path::PathBuf, _: u64, _: &mut Window, _: &mut Context<Shell>) {
    eprintln!("drift-gpui: --snapshot needs a build with --features snapshot");
    let _ = Duration::ZERO;
}
