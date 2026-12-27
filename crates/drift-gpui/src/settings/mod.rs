//! Settings: a dialog with its sections listed down the left and the chosen one beside them. Sections join the
//! list as they are built.

mod about;
mod accounts;
mod appearance;
mod browser;
mod code;
mod colors;
mod connect;
mod fields;
pub mod fonts;
mod general;
mod images;
mod languages;
mod local;
mod mcp;
mod notifications;
mod options;
mod panel;
mod permissions;
mod plugins;
mod prompts;
mod providers;
mod registry;
#[cfg_attr(target_family = "wasm", path = "../web/access.rs")]
mod remote;
pub mod rows;
mod rules;
mod search;
mod shortcuts;
mod skills;
mod splash;
mod storage;
mod thinking;
mod tools;
mod usage;
mod voice;
mod websearch;

use std::collections::HashSet;
use std::future::Future;

use gpui_kit::{
    AnyElement, Context, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, div, prelude::FluentBuilder as _, svg,
};

use crate::app::Shell;
use crate::design::{color, corner_px, icon_px, motion, px, reach, slim, text_px, touch};
use crate::engine::Error;
use crate::i18n::t;
use crate::modal::Modal;

pub use providers::Providers;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Section {
    General,
    Appearance,
    Code,
    Notifications,
    Voice,
    Shortcuts,
    Tools,
    Browser,
    Providers,
    Usage,
    Skills,
    Mcp,
    Plugins,
    Languages,
    Prompts,
    Permissions,
    Storage,
    Remote,
    About,
}

impl Section {
    /// The section at `at` in the order the list shows them.
    #[cfg(feature = "snapshot")]
    pub fn nth(at: usize) -> Option<Self> {
        GROUPS.iter().flat_map(|(_, sections)| *sections).nth(at).copied()
    }

    fn label(self) -> &'static str {
        match self {
            Self::General => "settings.tab.general",
            Self::Appearance => "settings.general.section.appearance",
            Self::Code => "drift.settings.code",
            Self::Notifications => "drift.settings.notifications",
            Self::Voice => "drift.voice",
            Self::Shortcuts => "settings.tab.shortcuts",
            Self::Tools => "drift.settings.execution",
            Self::Browser => "drift.settings.browser.title",
            Self::Providers => "settings.providers.title",
            Self::Usage => "drift.usage.title",
            Self::Skills => "drift.settings.skills",
            Self::Mcp => "dialog.mcp.title",
            Self::Plugins => "drift.settings.plugins",
            Self::Languages => "drift.lsp.title",
            Self::Prompts => "drift.settings.prompts",
            Self::Permissions => "drift.settings.permissions",
            Self::Storage => "drift.storage",
            Self::Remote => "drift.remote.title",
            Self::About => "drift.settings.about",
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Self::General => "icons/settings.svg",
            Self::Appearance => "icons/palette.svg",
            Self::Code => "icons/code-xml.svg",
            Self::Notifications => "icons/bell.svg",
            Self::Voice => "icons/mic.svg",
            Self::Shortcuts => "icons/keyboard.svg",
            Self::Tools => "icons/wrench.svg",
            Self::Browser => "icons/globe.svg",
            Self::Providers => "icons/cpu.svg",
            Self::Usage => "icons/gauge.svg",
            Self::Skills => "icons/book-open.svg",
            Self::Mcp => "icons/plug.svg",
            Self::Plugins => "icons/puzzle.svg",
            Self::Languages => "icons/server.svg",
            Self::Prompts => "icons/message-square-text.svg",
            Self::Permissions => "icons/shield-check.svg",
            Self::Storage => "icons/database.svg",
            Self::Remote => "icons/wifi.svg",
            Self::About => "icons/info.svg",
        }
    }
}

/// The sections by group, in the order the list shows them.
const GROUPS: [(&str, &[Section]); 3] = [
    (
        "settings.section.desktop",
        &[
            Section::General,
            Section::Appearance,
            Section::Code,
            Section::Notifications,
            Section::Voice,
            Section::Shortcuts,
        ],
    ),
    (
        "settings.section.server",
        &[
            Section::Tools,
            Section::Browser,
            Section::Providers,
            Section::Usage,
            Section::Skills,
            Section::Mcp,
            Section::Plugins,
            Section::Languages,
            Section::Prompts,
            Section::Permissions,
        ],
    ),
    (
        "drift.settings.section",
        &[Section::Storage, Section::Remote, Section::About],
    ),
];

pub struct Settings {
    pub section: Section,
    /// A phone shows the sections, not the chosen one.
    listing: bool,
    search: search::Search,
    pub providers: Providers,
    /// The engine's own settings, once read.
    pub engine: Option<drift_types::api::EngineSettings>,
    /// What went wrong reading or saving them.
    pub error: Option<String>,
    /// What just went right.
    notice: Option<String>,
    colors: colors::Colors,
    /// The shortcut being changed.
    capture: Option<shortcuts::Capture>,
    /// The rows opened to show the panel under them.
    unfolded: HashSet<SharedString>,
    /// The shell timeout is being typed rather than picked.
    custom_timeout: bool,
    web: websearch::Web,
    browser: browser::Browser,
    skills: skills::Skills,
    registry: registry::Browse,
    mcp: mcp::Mcp,
    plugins: plugins::Plugins,
    languages: languages::Languages,
    prompts: prompts::Prompts,
    permissions: permissions::Permissions,
    storage: storage::Kept,
    remote: remote::Remote,
    voice: voice::Voice,
    images: Option<drift_types::api::ImageGenerationState>,
}

impl Settings {
    /// Names the section's page shown.
    fn page(&self) -> SharedString {
        let within = match self.section {
            Section::Prompts => Some(self.prompts.page()),
            Section::Mcp => self.mcp.page().map(str::to_string).or_else(|| self.registry.page()),
            _ => self.registry.page().or_else(|| self.plugins.page()),
        };
        let form = self.mcp.form.is_some();
        format!(
            "settings-{}-{}-{form}",
            self.section.label(),
            within.unwrap_or_default()
        )
        .into()
    }
}

impl Settings {
    /// Whether a phone shows the sections: until one is chosen or searched for.
    pub fn lists(&self, cx: &gpui_kit::App) -> bool {
        self.listing && self.search.query(cx).is_none()
    }

    /// On a phone, back from a section to the list of them; false when that is what shows.
    pub fn leave_section(&mut self) -> bool {
        slim() && !std::mem::replace(&mut self.listing, true)
    }
}

impl Shell {
    pub fn open_settings(&mut self, section: Section, window: &mut Window, cx: &mut Context<Self>) {
        fonts::read(cx);
        let settings = Settings {
            section,
            listing: section == Section::General,
            search: search::Search::new(window, cx),
            providers: Providers::new(window, cx),
            engine: None,
            error: None,
            notice: None,
            colors: colors::Colors::new(&self.prefs, window, cx),
            capture: None,
            unfolded: HashSet::new(),
            custom_timeout: false,
            web: websearch::Web::default(),
            browser: browser::Browser::default(),
            skills: Default::default(),
            registry: Default::default(),
            mcp: Default::default(),
            plugins: Default::default(),
            languages: Default::default(),
            prompts: Default::default(),
            permissions: Default::default(),
            storage: Default::default(),
            remote: Default::default(),
            voice: Default::default(),
            images: None,
        };
        if !touch() {
            settings.search.focus(window, cx);
        }
        self.modal.open = Some(Modal::Settings(Box::new(settings)));
        self.show_section(section, cx);
        self.read_engine_settings(cx);
        cx.notify();
    }

    /// Makes the open settings anew where they are, for boxes worded in a language no longer spoken.
    pub fn reopen_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((section, listing)) = self.settings().map(|settings| (settings.section, settings.listing)) else {
            return;
        };
        self.open_settings(section, window, cx);
        if let Some(settings) = self.settings() {
            settings.listing = listing;
        }
    }

    pub fn settings(&mut self) -> Option<&mut Settings> {
        match &mut self.modal.open {
            Some(Modal::Settings(settings)) => Some(settings),
            _ => None,
        }
    }

    fn show_section(&mut self, section: Section, cx: &mut Context<Self>) {
        if let Some(settings) = self.settings() {
            settings.section = section;
            settings.error = None;
            settings.notice = None;
            settings.mcp.close();
            settings.registry.close();
            settings.plugins.close();
            settings.capture = None;
        }
        match section {
            Section::Usage => self.refresh_linked_usage(false, cx),
            Section::Tools => {
                self.read_web_search(cx);
                self.read_image_generation(cx);
            }
            Section::Browser => {
                self.read_browser_engines(cx);
                self.read_workspace_browser(cx);
            }
            Section::Skills => self.read_skills(cx),
            Section::Mcp => {
                self.read_mcp(cx);
                self.read_plugins(cx);
            }
            Section::Plugins => {
                self.read_mcp(cx);
                self.read_plugins(cx);
                self.read_registry(false, cx);
            }
            Section::Languages => self.read_language_servers(cx),
            Section::Prompts => self.read_prompts(cx),
            Section::Permissions => self.read_permissions(cx),
            Section::Storage => self.read_storage(cx),
            Section::Remote => self.read_remote(cx),
            Section::Voice => self.read_voice(cx),
            _ => {}
        }
        cx.notify();
    }

    fn settings_error(&mut self, error: impl Into<String>, cx: &mut Context<Self>) {
        if let Some(settings) = self.settings() {
            settings.error = Some(error.into());
        }
        cx.notify();
    }

    /// Waits for `asked` and hands its answer to the open settings, or shows why there is none.
    fn ask<T: 'static>(
        &mut self,
        asked: impl Future<Output = Result<T, Error>> + 'static,
        take: impl FnOnce(&mut Settings, T) + 'static,
        cx: &mut Context<Self>,
    ) {
        if let Some(settings) = self.settings() {
            settings.error = None;
            settings.notice = None;
        }
        cx.spawn(async move |this, cx| {
            let answer = asked.await;
            this.update(cx, |this, cx| {
                if let Some(settings) = this.settings() {
                    match answer {
                        Ok(value) => take(settings, value),
                        Err(error) => settings.error = Some(error.to_string()),
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }
}

/// How wide a page grows, so a control stays near what it is for.
const PAGE: f32 = 820.;

pub fn render(shell: &Shell, settings: &Settings, window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    let body = match settings.search.query(cx) {
        Some(query) => search::results(&query, cx),
        None => section(shell, settings, window, cx),
    };
    div()
        .flex()
        .flex_1()
        .min_h_0()
        .size_full()
        .children((!slim() || settings.lists(cx)).then(|| nav(settings, cx)))
        .children((!slim() || !settings.lists(cx)).then(|| {
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .child(header(settings, cx))
                .child(
                    div()
                        .id(settings.shown_page(cx))
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .restrict_scroll_to_axis()
                        .px(px(if slim() { 16. } else { 32. }))
                        .pt(px(8.))
                        .pb(px(32.))
                        .child(motion::rise_in(
                            div()
                                .w_full()
                                .max_w(px(PAGE))
                                .mx_auto()
                                .children(banner(settings))
                                .child(body),
                            "page",
                            motion::ENTER,
                        )),
                )
        }))
        .into_any_element()
}

fn section(shell: &Shell, settings: &Settings, window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    match settings.section {
        Section::General => general::render(shell, settings.engine.as_ref(), cx),
        Section::Appearance => appearance::render(shell, &settings.colors, window, cx),
        Section::Code => code::render(shell, window, cx),
        Section::Notifications => notifications::render(shell, cx),
        Section::Voice => voice::render(shell, settings, window, cx),
        Section::Shortcuts => shortcuts::render(shell, settings.capture.as_ref(), cx),
        Section::Tools => tools::render(settings, window, cx),
        Section::Browser => browser::render(shell, settings, window, cx),
        Section::Providers => providers::render(shell, &settings.providers, cx),
        Section::Usage => usage::render(shell, cx),
        Section::Skills => skills::render(shell, settings, window, cx),
        Section::Mcp => mcp::render(shell, settings, window, cx),
        Section::Plugins => plugins::render(shell, settings, window, cx),
        Section::Languages => languages::render(&settings.languages, cx),
        Section::Prompts => prompts::render(shell, settings, window, cx),
        Section::Permissions => permissions::render(shell, settings, window, cx),
        Section::Storage => storage::render(settings, cx),
        Section::Remote => remote::render(shell, settings, window, cx),
        Section::About => about::render(shell, window, cx),
    }
}

/// What went wrong, or else what just went right.
fn banner(settings: &Settings) -> Option<AnyElement> {
    let failed = settings.error.clone().map(|error| (error, color::danger()));
    let (text, ink) = failed.or_else(|| settings.notice.clone().map(|notice| (notice, color::ok())))?;
    let banner = div()
        .mb(px(12.))
        .rounded(corner_px(6.))
        .border_1()
        .border_color(ink.opacity(0.35))
        .bg(ink.opacity(0.1))
        .px(px(12.))
        .py(px(8.))
        .text_size(text_px(12.))
        .text_color(ink)
        .child(text);
    Some(banner.into_any_element())
}

fn nav(settings: &Settings, cx: &mut Context<Shell>) -> AnyElement {
    let current = settings.section;
    let top = slim().then(|| header(settings, cx).into_any_element());
    let groups = GROUPS.iter().enumerate().map(|(at, (label, sections))| {
        // Fingers have no shortcuts.
        let sections = sections
            .iter()
            .filter(|section| !touch() || **section != Section::Shortcuts);
        let items = sections.map(|&section| {
            let on = section == current && !slim();
            div()
                .id(SharedString::from(format!("settings-nav-{}", section.label())))
                .flex()
                .items_center()
                .gap(px(10.))
                .px(px(8.))
                .h(reach(30., 44.))
                .rounded(corner_px(6.))
                .text_size(text_px(if slim() { 14. } else { 13. }))
                .cursor_pointer()
                .text_color(if on { color::ink() } else { color::ink_muted() })
                .when(on, |item| item.bg(color::selected()).font_weight(FontWeight::MEDIUM))
                .when(!on, |item| {
                    item.hover(|item| item.bg(color::hover()).text_color(color::ink()))
                })
                .on_click(cx.listener(move |shell, _, window, cx| shell.choose_section(section, window, cx)))
                .child(svg().path(section.icon()).size(icon_px(15.)).text_color(if on {
                    color::ink()
                } else {
                    color::ink_faint()
                }))
                .child(div().truncate().child(t(section.label())))
        });
        div()
            .mb(px(16.))
            // What a phone's list starts with needs no name.
            .children((!slim() || at > 0).then(|| {
                div()
                    .px(px(8.))
                    .pb(px(6.))
                    .text_size(text_px(12.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(color::ink_faint())
                    .child(t(label))
            }))
            .child(div().flex().flex_col().gap(px(1.)).children(items))
    });
    let list = div()
        .id("settings-nav")
        .flex()
        .flex_col()
        .flex_shrink_0()
        .w(px(208.))
        .overflow_y_scroll()
        .restrict_scroll_to_axis()
        .when(!slim(), |nav| nav.bg(color::bg()))
        .border_r_1()
        .border_color(color::edge_soft())
        .px(px(10.))
        .py(px(16.))
        .when(slim(), |nav| nav.w_full().flex_1().min_h_0().border_r_0().pt(px(8.)))
        .children(groups);
    match top {
        // The title, the search and the way out stay while the list scrolls.
        Some(top) => div()
            .flex()
            .flex_col()
            .size_full()
            .child(top)
            .child(list)
            .into_any_element(),
        None => list.into_any_element(),
    }
}

fn header(settings: &Settings, cx: &mut Context<Shell>) -> impl IntoElement {
    let close = div()
        .id("settings-close")
        .flex()
        .items_center()
        .justify_center()
        .size(reach(28., 44.))
        .rounded(corner_px(6.))
        .cursor_pointer()
        .hover(|button| button.bg(color::hover()))
        .child(
            svg()
                .path("icons/x.svg")
                .size(icon_px(16.))
                .text_color(color::ink_faint()),
        )
        .on_click(cx.listener(|shell, _, _, cx| shell.close_modal(cx)));
    let back = (slim() && !settings.lists(cx)).then(|| {
        panel::icon_button("settings-back", "icons/arrow-left.svg", t("common.goBack"))
            .mr(px(8.))
            .size(reach(28., 44.))
            .on_click(cx.listener(|shell, _, window, cx| {
                shell.back(window, cx);
            }))
    });
    let listing = slim() && settings.lists(cx);
    let search = (!slim() || listing || settings.search.query(cx).is_some()).then(|| settings.search.render(cx));
    let (beside, below) = if slim() { (None, search) } else { (search, None) };
    let title = div()
        .text_size(text_px(if slim() { 18. } else { 16. }))
        .font_weight(FontWeight::SEMIBOLD)
        .flex_1()
        .pr(px(12.))
        .child(t(match listing {
            true => "sidebar.settings",
            false => settings.section.label(),
        }));
    let bar = div()
        .flex()
        .items_center()
        .justify_between()
        .children(back)
        .child(title)
        .children(beside)
        .child(close.ml(px(8.)));
    div()
        .flex()
        .flex_col()
        .flex_shrink_0()
        .gap(px(8.))
        .map(|header| match (slim(), listing) {
            (true, true) => header.px(px(18.)).pt(px(4.)).pb(px(8.)),
            (true, false) => header.px(px(12.)).pt(px(4.)).pb(px(8.)),
            (false, _) => header.pl(px(32.)).pr(px(16.)).py(px(16.)),
        })
        .child(bar)
        .children(below)
}
