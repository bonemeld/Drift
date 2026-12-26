//! The search box over Settings: rows of every section by their titles and descriptions, a click going to theirs.

use gpui_kit::component::Sizable as _;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::{
    AnyElement, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement as _, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, Subscription, Window, div, prelude::FluentBuilder as _, svg,
};

use super::{Section, Settings, fields, panel, rows};
use crate::app::Shell;
use crate::design::{color, corner_px, icon_px, px, slim, text_px};
use crate::i18n::{find, t};
use crate::keybinds::KEYBINDS;

/// A search that finds more than this wants another word.
const MOST: usize = 40;

type Row = (&'static str, &'static str);

/// Each section's rows by the labels of their title and description; a row with none is found by its title alone.
const ROWS: [(Section, &[Row]); 18] = [
    (
        Section::General,
        &[
            (
                "settings.general.row.language.title",
                "settings.general.row.language.description",
            ),
            (
                "drift.settings.dayDividers.title",
                "drift.settings.dayDividers.description",
            ),
            (
                "drift.settings.responseAnimation.title",
                "drift.settings.responseAnimation.description",
            ),
            (
                "drift.settings.responseAnimation.speed.title",
                "drift.settings.responseAnimation.speed.description",
            ),
            ("drift.preview.settings.title", "drift.preview.settings.description"),
            (
                "settings.updates.row.startup.title",
                "settings.updates.row.startup.description",
            ),
            (
                "command.permissions.autoaccept.enable",
                "toast.permissions.autoaccept.on.description",
            ),
            (
                "settings.general.row.reasoningSummaries.title",
                "settings.general.row.reasoningSummaries.description",
            ),
            (
                "drift.settings.toolErrors.title",
                "drift.settings.toolErrors.description",
            ),
            (
                "drift.settings.collapseCommands.title",
                "drift.settings.collapseCommands.description",
            ),
            (
                "drift.settings.groupTools.title",
                "drift.settings.groupTools.description",
            ),
            (
                "drift.settings.editedFiles.title",
                "drift.settings.editedFiles.description",
            ),
            (
                "drift.settings.autoCompact.title",
                "drift.settings.autoCompact.description",
            ),
            ("drift.settings.compactAt.title", "drift.settings.compactAt.description"),
            (
                "drift.settings.summaries.collapsible.title",
                "drift.settings.summaries.collapsible.description",
            ),
            (
                "drift.settings.summaries.collapsed.title",
                "drift.settings.summaries.collapsed.description",
            ),
        ],
    ),
    (
        Section::Appearance,
        &[
            ("settings.general.row.theme.title", ""),
            ("drift.accent.title", "drift.accent.description"),
            ("drift.backdrop.title", "drift.backdrop.description"),
            ("drift.corners.title", "drift.corners.description"),
            ("drift.textSize.interface", "drift.textSize.interface.description"),
            ("drift.textSize.conversation", "drift.textSize.conversation.description"),
            ("drift.textSize.sidebar", "drift.textSize.sidebar.description"),
            ("drift.textSize.composer", "drift.textSize.composer.description"),
            ("drift.textSize.ui", "drift.textSize.ui.description"),
            ("drift.textSize.settings", "drift.textSize.settings.description"),
            ("drift.textSize.icons", "drift.textSize.icons.description"),
            (
                "settings.general.row.uiFont.title",
                "settings.general.row.uiFont.description",
            ),
            ("drift.settings.thinking", "drift.settings.thinking.preview.description"),
            ("drift.settings.waiting.title", "drift.settings.waiting.description"),
            (
                "drift.settings.composerCards.style.title",
                "drift.settings.composerCards.style.description",
            ),
            (
                "drift.settings.composerCards.todos.title",
                "drift.settings.composerCards.todos.description",
            ),
            (
                "drift.settings.composerCards.tasks.title",
                "drift.settings.composerCards.tasks.description",
            ),
            (
                "drift.settings.composerCards.revert.title",
                "drift.settings.composerCards.revert.description",
            ),
            (
                "drift.settings.thinking.style.title",
                "drift.settings.thinking.style.description",
            ),
            (
                "drift.settings.thinking.tint.title",
                "drift.settings.thinking.tint.description",
            ),
            (
                "drift.settings.thinking.speed.title",
                "drift.settings.thinking.speed.description",
            ),
            (
                "drift.settings.thinking.label.title",
                "drift.settings.thinking.label.description",
            ),
            (
                "drift.settings.thinking.shimmer.title",
                "drift.settings.thinking.shimmer.description",
            ),
            ("startup.settings.show.title", "startup.settings.show.description"),
            ("startup.settings.mascot.title", "startup.settings.mascot.description"),
            ("startup.settings.exit.title", "startup.settings.exit.description"),
            (
                "startup.settings.duration.title",
                "startup.settings.duration.description",
            ),
            ("startup.settings.font.title", "startup.settings.font.description"),
        ],
    ),
    (
        Section::Code,
        &[
            (
                "settings.general.row.font.title",
                "settings.general.row.font.description",
            ),
            ("drift.code.syntaxTheme.title", "drift.code.syntaxTheme.description"),
            ("drift.code.fontSize.title", "drift.code.fontSize.description"),
            ("drift.code.tabWidth.title", "drift.code.tabWidth.description"),
            ("drift.code.wordWrap.title", "drift.code.wordWrap.description"),
            ("drift.code.diffWordWrap.title", "drift.code.diffWordWrap.description"),
            ("drift.code.lineNumbers.title", "drift.code.lineNumbers.description"),
            ("drift.code.diffIndicator.title", "drift.code.diffIndicator.description"),
        ],
    ),
    (
        Section::Notifications,
        &[
            (
                "settings.general.notifications.agent.title",
                "settings.general.notifications.agent.description",
            ),
            (
                "settings.general.sounds.agent.title",
                "settings.general.sounds.agent.description",
            ),
            (
                "settings.general.notifications.permissions.title",
                "settings.general.notifications.permissions.description",
            ),
            (
                "settings.general.sounds.permissions.title",
                "settings.general.sounds.permissions.description",
            ),
            (
                "settings.general.notifications.errors.title",
                "settings.general.notifications.errors.description",
            ),
            (
                "settings.general.sounds.errors.title",
                "settings.general.sounds.errors.description",
            ),
            ("drift.settings.sound.chooseCustom", ""),
        ],
    ),
    (
        Section::Voice,
        &[
            (
                "drift.voice.dictation.enabled.title",
                "drift.voice.dictation.enabled.description",
            ),
            ("drift.voice.input.title", "drift.voice.input.description"),
            ("drift.voice.provider.title", "drift.voice.provider.description"),
            ("drift.voice.model.title", "drift.voice.model.description"),
            ("drift.voice.model.storage.title", "drift.voice.model.storage.ready"),
            ("drift.voice.acceleration.title", ""),
            (
                "drift.voice.dictation.language.title",
                "drift.voice.dictation.language.description",
            ),
            (
                "drift.voice.dictation.keyterms.title",
                "drift.voice.dictation.keyterms.description",
            ),
            ("drift.voice.read.enabled.title", "drift.voice.read.enabled.description"),
            (
                "drift.voice.read.provider.title",
                "drift.voice.read.provider.description",
            ),
            ("drift.voice.read.voice.title", "drift.voice.read.voice.description"),
            ("drift.voice.read.auto.title", "drift.voice.read.auto.description"),
        ],
    ),
    (
        Section::Tools,
        &[
            (
                "drift.settings.shellTimeout.title",
                "drift.settings.shellTimeout.description",
            ),
            (
                "drift.settings.backgroundLimit.title",
                "drift.settings.backgroundLimit.description",
            ),
            (
                "drift.settings.delegationDepth.title",
                "drift.settings.delegationDepth.description",
            ),
            ("drift.settings.tagLimits.title", "drift.settings.tagLimits.description"),
            (
                "drift.settings.shellTimeout.customMinutes",
                "drift.settings.shellTimeout.customDescription",
            ),
            (
                "drift.settings.toolSearch.title",
                "drift.settings.toolSearch.description",
            ),
            (
                "drift.settings.resumeTurns.title",
                "drift.settings.resumeTurns.description",
            ),
            (
                "drift.settings.retryRefusals.title",
                "drift.settings.retryRefusals.description",
            ),
            (
                "drift.settings.promptCache.warming.title",
                "drift.settings.promptCache.warming.description",
            ),
            (
                "drift.settings.promptCache.interval.title",
                "drift.settings.promptCache.interval.description",
            ),
            (
                "drift.settings.promptCache.window.title",
                "drift.settings.promptCache.window.description",
            ),
            (
                "drift.settings.promptCache.prompt.title",
                "drift.settings.promptCache.prompt.description",
            ),
            (
                "drift.settings.promptCache.subagent.title",
                "drift.settings.promptCache.subagent.description",
            ),
            (
                "drift.settings.webSearch.provider.title",
                "drift.settings.webSearch.provider.description",
            ),
            ("drift.settings.imageGeneration.provider.title", ""),
            (
                "drift.settings.imageGeneration.size.title",
                "drift.settings.imageGeneration.size.description",
            ),
            (
                "drift.settings.imageGeneration.payFirst.title",
                "drift.settings.imageGeneration.payFirst.description",
            ),
        ],
    ),
    (
        Section::Browser,
        &[
            (
                "drift.settings.browser.enabled.title",
                "drift.settings.browser.enabled.description",
            ),
            (
                "drift.settings.browser.engine.title",
                "drift.settings.browser.engine.description",
            ),
            (
                "drift.settings.browser.storage.title",
                "drift.settings.browser.storage.description",
            ),
            (
                "drift.settings.browser.window.title",
                "drift.settings.browser.window.description",
            ),
            ("drift.settings.browser.engines", ""),
            (
                "drift.settings.browser.credentials",
                "drift.settings.browser.credentialsHint",
            ),
        ],
    ),
    (
        Section::Providers,
        &[
            ("dialog.provider.search.placeholder", ""),
            ("settings.providers.section.connected", ""),
            ("provider.connect.method.apiKey", ""),
            ("provider.connect.oauth.code.placeholder", ""),
            ("drift.lmStudio.apiToken", "drift.lmStudio.description"),
            ("drift.lmStudio.refresh", ""),
            (
                "drift.providers.options.hourCache.title",
                "drift.providers.options.hourCache.description",
            ),
        ],
    ),
    (
        Section::Usage,
        &[
            ("drift.usage.title", "drift.usage.settingsDescription"),
            ("drift.usage.session", ""),
            ("drift.usage.weekly", ""),
        ],
    ),
    (
        Section::Skills,
        &[
            ("drift.settings.skills", "drift.skills.empty"),
            ("drift.plugins.tab.registry", "drift.skills.registrySource"),
            ("drift.registry.sources", "drift.registry.sources.pluginsDescription"),
        ],
    ),
    (
        Section::Mcp,
        &[
            ("drift.mcp.servers", ""),
            ("drift.mcp.registry", ""),
            ("drift.mcp.add", ""),
            ("drift.mcp.name", ""),
            ("drift.mcp.form.command", ""),
            ("drift.mcp.form.environment", ""),
            ("drift.mcp.form.url", ""),
            ("drift.mcp.form.headers", ""),
            ("drift.registry.sources", "drift.registry.sources.mcpDescription"),
        ],
    ),
    (
        Section::Plugins,
        &[
            ("drift.settings.plugins", "drift.plugins.empty"),
            ("drift.plugins.tab.registry", "drift.plugins.registrySource"),
            ("drift.registry.sources", "drift.registry.sources.pluginsDescription"),
            ("drift.plugins.reload", ""),
        ],
    ),
    (Section::Languages, &[("drift.lsp.title", "")]),
    (
        Section::Prompts,
        &[
            (
                "drift.settings.prompts.group.base",
                "drift.settings.prompts.familyDescription",
            ),
            (
                "drift.settings.prompts.systemPrompt",
                "drift.settings.prompts.allDescription",
            ),
            ("settings.agents.title", "drift.settings.prompts.agentsDescription"),
            ("drift.settings.prompts.group.subagents", ""),
            ("command.category.model", ""),
            (
                "drift.settings.prompts.agentPrompt",
                "drift.settings.prompts.inheritsFamily",
            ),
            ("drift.settings.prompts.variant", ""),
            (
                "drift.settings.prompts.tools",
                "drift.settings.prompts.toolsDescription",
            ),
            ("drift.settings.permissions", ""),
        ],
    ),
    (
        Section::Permissions,
        &[
            ("drift.permissions.rules", "drift.permissions.rulesDescription"),
            ("drift.permissions.grants", ""),
        ],
    ),
    (
        Section::Storage,
        &[
            (
                "drift.storage.sessions.total",
                "drift.storage.sessions.total.description",
            ),
            (
                "drift.storage.sessions.subagent",
                "drift.storage.sessions.subagent.description",
            ),
            (
                "drift.storage.sessions.archived",
                "drift.storage.sessions.archived.description",
            ),
            ("drift.storage.prune", "drift.storage.prune.description"),
            ("drift.storage.compact", "drift.storage.compact.description"),
        ],
    ),
    (
        Section::Remote,
        &[
            ("drift.remote.enable", "drift.remote.enableDescription"),
            ("drift.remote.tunnel.title", "drift.remote.tunnel.description"),
            ("drift.remote.browser.title", "drift.remote.browser.description"),
            ("drift.remote.devices.title", "drift.remote.devices.revokeAll"),
            ("drift.remote.certificate.title", "drift.remote.certificate.description"),
            ("drift.remote.connect.how", "drift.remote.connect.description"),
        ],
    ),
    (
        Section::About,
        &[
            ("drift.about.row.app.title", "drift.about.row.app.description"),
            ("drift.about.row.updates.title", "drift.about.row.updates.installed"),
            ("drift.about.row.website.title", "drift.about.row.website.description"),
        ],
    ),
];

pub struct Search {
    input: Entity<InputState>,
    _typing: Subscription,
}

impl Search {
    pub fn new(window: &mut Window, cx: &mut Context<Shell>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(t("drift.settings.search.placeholder")));
        let typing = cx.subscribe_in(
            &input,
            window,
            |shell, input, event: &InputEvent, window, cx| match event {
                InputEvent::Change => cx.notify(),
                InputEvent::PressEnter { .. } => {
                    if let Some(first) = found(&fields::text(input, cx)).first() {
                        shell.choose_section(first.section, window, cx);
                    }
                }
                _ => {}
            },
        );
        Self { input, _typing: typing }
    }

    /// What is typed, none while the box is empty.
    pub fn query(&self, cx: &gpui_kit::App) -> Option<String> {
        Some(fields::text(&self.input, cx)).filter(|query| !query.is_empty())
    }

    pub fn focus(&self, window: &mut Window, cx: &mut gpui_kit::App) {
        self.input.update(cx, |input, cx| input.focus(window, cx));
    }

    pub fn render(&self, cx: &mut Context<Shell>) -> AnyElement {
        let clear = self.query(cx).map(|_| {
            panel::icon_button("settings-search-clear", "icons/x.svg", t("drift.search.clear"))
                .size(px(20.))
                .on_click(cx.listener(|shell, _, window, cx| {
                    if let Some(settings) = shell.settings() {
                        let input = settings.search.input.clone();
                        fields::clear(&input, window, cx);
                        cx.notify();
                    }
                }))
        });
        rows::field(div())
            .flex()
            .items_center()
            .map(|field| match slim() {
                true => field.w_full().h(px(44.)),
                false => field.w(px(224.)),
            })
            .min_w_0()
            .pl(px(8.))
            .pr(px(4.))
            .rounded(corner_px(6.))
            .text_size(text_px(12.))
            .child(
                svg()
                    .path("icons/search.svg")
                    .size(icon_px(14.))
                    .flex_shrink_0()
                    .text_color(color::ink_faint()),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(Input::new(&self.input).appearance(false).small()),
            )
            .children(clear)
            .into_any_element()
    }
}

impl Shell {
    /// Shows a section chosen from the list or the search, which is over then.
    pub fn choose_section(&mut self, section: Section, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(settings) = self.settings() {
            let input = settings.search.input.clone();
            fields::clear(&input, window, cx);
            settings.listing = false;
        }
        self.show_section(section, cx);
    }
}

#[derive(Debug, PartialEq)]
struct Found {
    section: Section,
    title: &'static str,
    description: &'static str,
}

/// Rows with every word of `query` in their section, title or description, those titled like it first.
fn found(query: &str) -> Vec<Found> {
    let query = query.trim().to_lowercase();
    let words: Vec<&str> = query.split_whitespace().collect();
    if words.is_empty() {
        return Vec::new();
    }
    let shortcuts = KEYBINDS.iter().map(|keybind| (Section::Shortcuts, (keybind.label, "")));
    let mut found: Vec<Found> = ROWS
        .iter()
        .flat_map(|(section, rows)| rows.iter().map(|row| (*section, *row)))
        .chain(shortcuts)
        .filter(|(_, (title, _))| crate::host::UPDATES || !UPDATES.contains(title))
        .map(|(section, (title, description))| Found {
            section,
            title: find(title).unwrap_or_default(),
            description: find(description).unwrap_or_default(),
        })
        .filter(|row| {
            let text = format!("{} {} {}", t(row.section.label()), row.title, row.description).to_lowercase();
            words.iter().all(|word| text.contains(word))
        })
        .collect();
    found.sort_by_key(|row| {
        let title = row.title.to_lowercase();
        match title.find(&query) {
            Some(0) if title == query => 0,
            Some(0) => 1,
            Some(_) => 2,
            None => 3,
        }
    });
    found.truncate(MOST);
    found
}

/// The rows about this copy updating itself, which not every host has.
const UPDATES: [&str; 2] = ["drift.about.row.updates.title", "settings.updates.row.startup.title"];

pub fn results(query: &str, cx: &mut Context<Shell>) -> AnyElement {
    let found = found(query);
    if found.is_empty() {
        return panel::plain(t("drift.settings.search.empty"));
    }
    let lines = found.into_iter().enumerate().map(|(at, row)| {
        let section = row.section;
        rows::row(format!("settings-found-{at}"), row.title, row.description)
            .cursor_pointer()
            .hover(|row| row.bg(color::hover()))
            .on_click(cx.listener(move |shell, _, window, cx| shell.choose_section(section, window, cx)))
            .child(rows::badge(t(section.label()), color::ink_muted(), false))
            .into_any_element()
    });
    rows::card(lines).into_any_element()
}

impl Settings {
    /// Names the page shown, so each starts scrolled to its top.
    pub fn shown_page(&self, cx: &gpui_kit::App) -> gpui_kit::SharedString {
        match self.search.query(cx) {
            Some(_) => "settings-search-results".into(),
            None => self.page(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_row_has_its_labels() {
        for (_, rows) in &ROWS {
            for (title, description) in *rows {
                assert!(find(title).is_some(), "{title}");
                assert!(description.is_empty() || find(description).is_some(), "{description}");
            }
        }
    }

    #[test]
    fn every_word_must_match_and_titles_come_first() {
        assert!(found("  ").is_empty());
        assert!(found("no such setting anywhere").is_empty());
        let compact = found("Compact database");
        assert_eq!(
            (compact[0].section, compact[0].title),
            (Section::Storage, "Compact database")
        );
        let tunnel = found("remote anywhere");
        assert_eq!(tunnel[0].title, "Reach from anywhere");
        assert!(found("settings").len() <= MOST);
    }
}
