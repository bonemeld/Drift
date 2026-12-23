//! Settings: a dialog with its sections listed down the left and the chosen one beside them. Sections join the
//! list as they are built.

mod accounts;
mod appearance;
mod browser;
mod code;
mod connect;
mod fields;
mod general;
mod images;
mod local;
mod notifications;
mod options;
mod panel;
mod providers;
mod rows;
mod shortcuts;
mod tools;
mod usage;
mod websearch;

use std::collections::HashSet;
use std::future::Future;

use gpui_kit::{
    AnyElement, Context, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, div, prelude::FluentBuilder as _, svg,
};

use crate::app::Shell;
use crate::design::{color, corner_px, icon_px, px, text_px};
use crate::engine::Error;
use crate::i18n::t;
use crate::modal::Modal;

pub use providers::Providers;

#[derive(Clone, Copy, PartialEq)]
pub enum Section {
    General,
    Appearance,
    Code,
    Notifications,
    Shortcuts,
    Tools,
    Browser,
    Providers,
    Usage,
}

impl Section {
    fn label(self) -> &'static str {
        match self {
            Self::General => "settings.tab.general",
            Self::Appearance => "settings.general.section.appearance",
            Self::Code => "drift.settings.code",
            Self::Notifications => "drift.settings.notifications",
            Self::Shortcuts => "settings.tab.shortcuts",
            Self::Tools => "drift.settings.execution",
            Self::Browser => "drift.settings.browser.title",
            Self::Providers => "settings.providers.title",
            Self::Usage => "drift.usage.title",
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Self::General => "icons/settings.svg",
            Self::Appearance => "icons/palette.svg",
            Self::Code => "icons/code-xml.svg",
            Self::Notifications => "icons/bell.svg",
            Self::Shortcuts => "icons/keyboard.svg",
            Self::Tools => "icons/wrench.svg",
            Self::Browser => "icons/globe.svg",
            Self::Providers => "icons/cpu.svg",
            Self::Usage => "icons/gauge.svg",
        }
    }
}

/// The sections by group, in the order the list shows them.
const GROUPS: [(&str, &[Section]); 2] = [
    (
        "settings.section.desktop",
        &[
            Section::General,
            Section::Appearance,
            Section::Code,
            Section::Notifications,
            Section::Shortcuts,
        ],
    ),
    (
        "settings.section.server",
        &[Section::Tools, Section::Browser, Section::Providers, Section::Usage],
    ),
];

pub struct Settings {
    pub section: Section,
    pub providers: Providers,
    /// The engine's own settings, once read.
    pub engine: Option<drift_engine::api::settings::EngineSettings>,
    /// What went wrong reading or saving them.
    pub error: Option<String>,
    faces: appearance::Faces,
    /// The shortcut being changed.
    capture: Option<shortcuts::Capture>,
    /// The rows opened to show the panel under them.
    unfolded: HashSet<SharedString>,
    /// The shell timeout is being typed rather than picked.
    custom_timeout: bool,
    web: websearch::Web,
    browser: browser::Browser,
    images: Option<drift_engine::api::images::ImageGenerationState>,
}

impl Shell {
    pub fn open_settings(&mut self, section: Section, window: &mut Window, cx: &mut Context<Self>) {
        let settings = Settings {
            section,
            providers: Providers::new(window, cx),
            engine: None,
            error: None,
            faces: appearance::Faces::new(&self.prefs, window, cx),
            capture: None,
            unfolded: HashSet::new(),
            custom_timeout: false,
            web: websearch::Web::default(),
            browser: browser::Browser::default(),
            images: None,
        };
        self.modal.open = Some(Modal::Settings(Box::new(settings)));
        self.modal.focus_dialog(window, cx);
        self.show_section(section, cx);
        self.read_engine_settings(cx);
        cx.notify();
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

pub fn render(shell: &Shell, settings: &Settings, window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    let body = match settings.section {
        Section::General => general::render(shell, settings.engine.as_ref(), cx),
        Section::Appearance => appearance::render(shell, &settings.faces, cx),
        Section::Code => code::render(shell, &settings.faces, cx),
        Section::Notifications => notifications::render(shell, cx),
        Section::Shortcuts => shortcuts::render(shell, settings.capture.as_ref(), cx),
        Section::Tools => tools::render(settings, window, cx),
        Section::Browser => browser::render(shell, settings, window, cx),
        Section::Providers => providers::render(shell, &settings.providers, cx),
        Section::Usage => usage::render(shell, cx),
    };
    div()
        .flex()
        .flex_1()
        .min_h_0()
        .size_full()
        .child(nav(settings.section, cx))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .child(header(settings.section, cx))
                .child(
                    div()
                        .id("settings-content")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .px(px(16.))
                        .py(px(16.))
                        .children(settings.error.clone().map(|error| {
                            div()
                                .mb(px(12.))
                                .text_size(text_px(12.))
                                .text_color(color::danger())
                                .child(error)
                        }))
                        .child(body),
                ),
        )
        .into_any_element()
}

fn nav(current: Section, cx: &mut Context<Shell>) -> impl IntoElement {
    let groups = GROUPS.iter().map(|(label, sections)| {
        let items = sections.iter().map(|&section| {
            let on = section == current;
            div()
                .id(SharedString::from(format!("settings-nav-{}", section.label())))
                .flex()
                .items_center()
                .gap(px(10.))
                .px(px(8.))
                .py(px(6.))
                .rounded(corner_px(6.))
                .text_size(text_px(14.))
                .cursor_pointer()
                .text_color(if on { color::ink() } else { color::ink_muted() })
                .when(on, |item| item.bg(color::ink().opacity(0.08)))
                .when(!on, |item| {
                    item.hover(|item| item.bg(color::ink().opacity(0.05)).text_color(color::ink()))
                })
                .on_click(cx.listener(move |shell, _, _, cx| shell.show_section(section, cx)))
                .child(
                    svg()
                        .path(section.icon())
                        .size(icon_px(16.))
                        .text_color(color::ink_faint()),
                )
                .child(div().truncate().child(t(section.label())))
        });
        div()
            .mb(px(12.))
            .child(
                div()
                    .px(px(8.))
                    .pb(px(6.))
                    .text_size(text_px(10.9))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(color::ink_faint())
                    .child(t(label)),
            )
            .child(div().flex().flex_col().gap(px(2.)).children(items))
    });
    div()
        .id("settings-nav")
        .flex()
        .flex_col()
        .flex_shrink_0()
        .w(px(192.))
        .overflow_y_scroll()
        .border_r_1()
        .border_color(color::edge())
        .px(px(12.))
        .py(px(12.))
        .children(groups)
}

fn header(section: Section, cx: &mut Context<Shell>) -> impl IntoElement {
    let close = div()
        .id("settings-close")
        .flex()
        .items_center()
        .justify_center()
        .size(px(28.))
        .rounded(corner_px(6.))
        .cursor_pointer()
        .hover(|button| button.bg(color::raised()))
        .child(
            svg()
                .path("icons/x.svg")
                .size(icon_px(16.))
                .text_color(color::ink_faint()),
        )
        .on_click(cx.listener(|shell, _, _, cx| shell.close_modal(cx)));
    div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_between()
        .px(px(20.))
        .py(px(14.))
        .child(
            div()
                .text_size(text_px(14.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(t(section.label())),
        )
        .child(close)
}
