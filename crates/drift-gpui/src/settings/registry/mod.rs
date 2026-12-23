//! The registry tab Skills and Plugins share: a searched list of what Drift's registry and the user's sources offer.

pub mod sources;

use std::collections::HashSet;

use drift_engine::config::registry::{PluginKind, PluginRegistry, RegistryPlugin};
use gpui_kit::{
    AnyElement, Context, Div, FontWeight, InteractiveElement as _, IntoElement as _, ParentElement as _, SharedString,
    Stateful, StatefulInteractiveElement as _, Styled as _, Window, div, svg,
};

use super::fields::{self, Look};
use super::{Section, Settings, panel, rows};
use crate::app::Shell;
use crate::design::{color, control, corner_px, icon_px, px, text_px};
use crate::i18n::{find, t, t_with};
use sources::Sources;

#[derive(Default)]
pub struct Browse {
    /// The registry is shown rather than what is installed.
    pub open: bool,
    found: Option<PluginRegistry>,
    loading: bool,
    pub query: String,
    /// The category listed; every one when empty.
    category: String,
    /// The entry whose page is shown.
    pub chosen: Option<RegistryPlugin>,
    /// The chosen pack's skills that were turned off before installing it.
    pub excluded: HashSet<String>,
    pub sources: Option<Sources>,
}

impl Browse {
    /// The page shown in place of the installed list.
    pub fn page(&self) -> Option<String> {
        let chosen = self.chosen.as_ref().map(|plugin| format!("entry-{}", plugin.id));
        let sources = self
            .sources
            .as_ref()
            .map(|sources| format!("sources-{}", sources.editing()));
        chosen.or(sources).or_else(|| self.open.then(|| "registry".to_string()))
    }

    /// Everything the registries offer.
    pub fn offered(&self) -> impl Iterator<Item = &RegistryPlugin> {
        self.found.iter().flat_map(|found| &found.plugins)
    }

    /// Back to the installed list, keeping what was read.
    pub fn close(&mut self) {
        *self = Self {
            found: self.found.take(),
            loading: self.loading,
            ..Self::default()
        };
    }
}

/// Whether `section` lists the entry: Skills has skills and packs, Plugins the rest.
fn listed(section: Section, plugin: &RegistryPlugin) -> bool {
    let skills = matches!(plugin.kind, PluginKind::Skill | PluginKind::Skills);
    skills == (section == Section::Skills)
}

fn in_category(plugin: &RegistryPlugin, category: &str) -> bool {
    category.is_empty() || plugin.category == category
}

/// Whether an entry matches a search: its name, what it says of itself, its source, its hooks or its skills.
fn matches(plugin: &RegistryPlugin, query: &str) -> bool {
    let needle = query.trim().to_lowercase();
    let about = [&plugin.name, &plugin.id, &plugin.description, &plugin.category];
    let named = plugin.skills.iter().map(|skill| &skill.name);
    about
        .into_iter()
        .chain(&plugin.source_name)
        .chain(&plugin.hooks)
        .chain(named)
        .any(|text| text.to_lowercase().contains(&needle))
}

impl Shell {
    /// Reads the registries, again when `fresh`; what was read before stays shown meanwhile.
    pub fn read_registry(&mut self, fresh: bool, cx: &mut Context<Self>) {
        let client = self.client.clone();
        let Some(settings) = self.settings() else { return };
        if settings.registry.loading || (settings.registry.found.is_some() && !fresh) {
            return;
        }
        settings.registry.loading = true;
        cx.spawn(async move |this, cx| {
            let read = client.plugin_registry(fresh).await;
            this.update(cx, |this, cx| {
                let Some(settings) = this.settings() else { return };
                settings.registry.loading = false;
                match read {
                    Ok(found) => {
                        settings.registry.found = Some(found);
                    }
                    Err(error) => settings.error = Some(error.to_string()),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// Reads what the shown section's registries offer.
    fn read_offered(&mut self, fresh: bool, cx: &mut Context<Self>) {
        match self.settings().map(|settings| settings.section) {
            Some(Section::Mcp) => self.read_mcp_directory(fresh, cx),
            _ => self.read_registry(fresh, cx),
        }
    }

    fn show_registry(&mut self, open: bool, cx: &mut Context<Self>) {
        let Some(settings) = self.settings() else { return };
        settings.registry.close();
        settings.registry.open = open;
        settings.error = None;
        settings.notice = None;
        if open {
            self.read_offered(false, cx);
        }
        cx.notify();
    }

    pub fn edit_registry(&mut self, edit: impl FnOnce(&mut Browse), cx: &mut Context<Self>) {
        if let Some(settings) = self.settings() {
            edit(&mut settings.registry);
        }
        cx.notify();
    }
}

/// Installed or Registry, with the page's own button on the right.
pub fn tabs(open: bool, action: Option<AnyElement>, cx: &mut Context<Shell>) -> AnyElement {
    let options = vec![
        ("installed".into(), t("drift.plugins.tab.installed").into()),
        ("registry".into(), t("drift.plugins.tab.registry").into()),
    ];
    let picked = rows::segmented(
        "registry-tab",
        options,
        if open { "registry" } else { "installed" },
        std::rc::Rc::new(|shell, key, cx| shell.show_registry(key == "registry", cx)),
        cx,
    );
    div()
        .flex()
        .items_center()
        .justify_between()
        .mb(px(12.))
        .child(picked)
        .children(action)
        .into_any_element()
}

pub fn back(id: &'static str) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .gap(px(6.))
        .text_size(text_px(12.))
        .text_color(color::ink_faint())
        .cursor_pointer()
        .hover(|back| back.text_color(color::ink()))
        .child(
            svg()
                .path("icons/arrow-left.svg")
                .size(icon_px(14.))
                .text_color(color::ink_faint()),
        )
        .child(t("common.back"))
}

/// The search box, the sources button and a card for each entry that matches.
pub fn render(shell: &Shell, settings: &Settings, window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    let browse = &settings.registry;
    if let Some(sources) = &browse.sources {
        return sources::render(settings, sources, window, cx);
    }
    let failures = browse.found.iter().flat_map(|found| &found.failures).map(|failure| {
        let named = [("name", failure.name.as_str()), ("error", failure.error.as_str())];
        note(t_with("drift.registry.sources.failed", &named))
    });
    let shown: Vec<&RegistryPlugin> = browse
        .offered()
        .filter(|plugin| listed(settings.section, plugin) && in_category(plugin, &browse.category))
        .filter(|plugin| matches(plugin, &browse.query))
        .collect();
    let empty = shown.is_empty().then(|| {
        panel::plain(match browse.loading {
            true => t("common.loading"),
            false => t("drift.plugins.registryEmpty"),
        })
    });
    let cards: Vec<AnyElement> = shown
        .into_iter()
        .map(|plugin| plugin_card(shell, settings, plugin, cx))
        .collect();
    div()
        .flex()
        .flex_col()
        .gap(px(12.))
        .child(search(settings, window, cx))
        .children((settings.section == Section::Plugins).then(|| categories(browse, cx)))
        .children(failures)
        .children(empty)
        .child(div().grid().grid_cols(2).gap(px(8.)).children(cards))
        .into_any_element()
}

/// Something to know before going on, tinted as a warning.
pub fn note(text: impl Into<SharedString>) -> AnyElement {
    div()
        .rounded(corner_px(6.))
        .border_1()
        .border_color(color::warn().opacity(0.35))
        .bg(color::warn().opacity(0.1))
        .px(px(12.))
        .py(px(8.))
        .text_size(text_px(12.))
        .text_color(color::warn())
        .child(text.into())
        .into_any_element()
}

const CATEGORIES: [&str; 6] = ["safety", "quality", "workflow", "context", "notify", "languages"];

fn category_label(category: &str) -> String {
    let said = find(&format!("drift.plugins.category.{category}"));
    said.map_or_else(|| category.to_string(), str::to_string)
}

fn categories(browse: &Browse, cx: &mut Context<Shell>) -> AnyElement {
    let every = (SharedString::default(), t("drift.plugins.category.all").into());
    let options = CATEGORIES.map(|key| (key.into(), category_label(key).into()));
    let picked = rows::segmented(
        "registry-category",
        [every].into_iter().chain(options).collect(),
        &browse.category,
        std::rc::Rc::new(|shell, key, cx| shell.edit_registry(|registry| registry.category = key.to_string(), cx)),
        cx,
    );
    div().flex().child(picked).into_any_element()
}

fn search(settings: &Settings, window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    let says = match settings.section {
        Section::Skills => "drift.skills.registrySearch",
        _ => "drift.plugins.registrySearch",
    };
    let look = Look {
        placeholder: t(says).into(),
        live: true,
        ..Look::default()
    };
    let save: fields::Save =
        std::rc::Rc::new(|shell, text, cx| shell.edit_registry(|registry| registry.query = text, cx));
    let query = fields::saved(
        format!("registry-search-{says}"),
        (&settings.registry.query, look),
        save,
        window,
        cx,
    );
    let sources = rows::button("registry-sources", t("drift.registry.sources"))
        .on_click(cx.listener(|shell, _, _, cx| shell.open_sources(cx)));
    fields::line([query, sources.into_any_element()])
}

fn installed(settings: &Settings, plugin: &RegistryPlugin) -> bool {
    match settings.section {
        Section::Skills => settings.skills.has_pack(&plugin.id),
        _ => settings.plugins.has(plugin),
    }
}

fn plugin_card(shell: &Shell, settings: &Settings, plugin: &RegistryPlugin, cx: &mut Context<Shell>) -> AnyElement {
    let chosen = plugin.clone();
    let shown = Card {
        id: format!("registry-{}", plugin.id),
        image: plugin.image.as_deref(),
        name: &plugin.name,
        by: plugin.author.clone(),
        about: plugin.description.clone(),
        installed: installed(settings, plugin),
        badges: badges(plugin),
    };
    card(
        shell,
        shown,
        move |shell, cx| shell.choose_entry(chosen.clone(), cx),
        cx,
    )
}

/// One thing a registry offers: its logo, name and maker, what it is, and what kind of thing.
pub struct Card<'a> {
    pub id: String,
    pub image: Option<&'a str>,
    pub name: &'a str,
    pub by: String,
    pub about: String,
    pub installed: bool,
    pub badges: Vec<AnyElement>,
}

pub fn card(
    shell: &Shell,
    card: Card,
    choose: impl Fn(&mut Shell, &mut Context<Shell>) + 'static,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let tick = card.installed.then(|| {
        svg()
            .path("icons/check.svg")
            .flex_shrink_0()
            .size(icon_px(14.))
            .text_color(color::ok())
    });
    let name = div()
        .flex()
        .items_center()
        .gap(px(6.))
        .child(
            div()
                .truncate()
                .text_size(text_px(13.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(color::ink())
                .child(card.name.to_string()),
        )
        .children(tick);
    let head = div()
        .flex()
        .gap(px(10.))
        .child(shell.logo_tile(card.image, (card.name, 36.), cx))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(name)
                .child(div().truncate().child(card.by)),
        );
    div()
        .id(SharedString::from(card.id))
        .flex()
        .flex_col()
        .gap(px(8.))
        .min_w_0()
        .rounded(corner_px(8.))
        .border_1()
        .border_color(color::edge_strong())
        .p(px(12.))
        .text_size(text_px(11.5))
        .text_color(color::ink_faint())
        .cursor_pointer()
        .hover(|card| card.bg(color::raised().opacity(0.4)))
        .on_click(cx.listener(move |shell, _, _, cx| choose(shell, cx)))
        .child(head)
        .child(
            div()
                .line_clamp(2)
                .text_ellipsis()
                .text_size(text_px(12.))
                .text_color(color::ink_muted())
                .child(card.about),
        )
        .child(div().flex().flex_wrap().gap(px(4.)).children(card.badges))
        .into_any_element()
}

/// Whose source it is from, what kind of thing it is, and what a component is about and hooks into.
pub fn badges(plugin: &RegistryPlugin) -> Vec<AnyElement> {
    let mut badges: Vec<AnyElement> = plugin
        .source_name
        .iter()
        .map(|name| rows::badge(name.clone(), color::warn(), true))
        .collect();
    let kind = match plugin.kind {
        PluginKind::Skill => Some(t("drift.skills.single").to_string()),
        PluginKind::Skills => {
            let count = plugin.skills.len().to_string();
            Some(t_with("drift.skills.count", &[("count", &count)]))
        }
        PluginKind::Bundle => Some(t("drift.bundles.badge").to_string()),
        PluginKind::Wasm => None,
    };
    badges.extend(kind.map(|kind| rows::badge(kind, color::accent(), true)));
    if matches!(plugin.kind, PluginKind::Wasm | PluginKind::Bundle) && !plugin.category.is_empty() {
        badges.push(rows::badge(category_label(&plugin.category), color::accent(), true));
    }
    let hooks = plugin.hooks.iter();
    badges.extend(hooks.map(|hook| rows::badge(hook.clone(), color::ink_muted(), false)));
    badges
}

/// The top of an entry's page: its logo, who made it, what it is, its page and where it goes.
pub fn heading(shell: &Shell, plugin: &RegistryPlugin, folder: String, cx: &mut Context<Shell>) -> AnyElement {
    let made = [&plugin.author, &plugin.version].into_iter();
    let made: Vec<_> = made.filter(|part| !part.is_empty()).cloned().collect();
    let page = plugin.source.starts_with("https://").then(|| plugin.source.clone());
    let shown = Heading {
        image: plugin.image.as_deref(),
        name: &plugin.name,
        by: made.join(" \u{b7} "),
        about: plugin.description.clone(),
        links: page.map(|page| (t("drift.plugins.source"), page)).into_iter().collect(),
        note: folder,
    };
    heading_of(shell, shown, cx)
}

/// What an entry's page starts with.
pub struct Heading<'a> {
    pub image: Option<&'a str>,
    pub name: &'a str,
    pub by: String,
    pub about: String,
    /// Pages to open, by what each is called.
    pub links: Vec<(&'static str, String)>,
    pub note: String,
}

pub fn heading_of(shell: &Shell, heading: Heading, cx: &mut Context<Shell>) -> AnyElement {
    let links = heading.links.into_iter().map(|(label, url)| {
        div()
            .id(label)
            .text_color(color::accent())
            .cursor_pointer()
            .hover(|link| link.underline())
            .on_click(move |_, _, cx| cx.open_url(&url))
            .child(label)
    });
    div()
        .flex()
        .gap(px(12.))
        .text_size(text_px(12.))
        .text_color(color::ink_faint())
        .child(shell.logo_tile(heading.image, (heading.name, 48.), cx))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .text_size(text_px(15.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(color::ink())
                        .child(heading.name.to_string()),
                )
                .child(heading.by)
                .child(
                    div()
                        .mt(px(8.))
                        .text_size(text_px(13.))
                        .text_color(color::ink_muted())
                        .child(heading.about),
                )
                .child(div().mt(px(8.)).flex().gap(px(12.)).children(links).child(heading.note)),
        )
        .into_any_element()
}

/// Cancel and the button that installs, which `usable` lights.
pub fn install_buttons(
    label: &'static str,
    usable: bool,
    install: fn(&mut Shell, &mut Context<Shell>),
    cx: &mut Context<Shell>,
) -> AnyElement {
    let cancel = rows::button("registry-cancel", t("common.cancel"))
        .on_click(cx.listener(|shell, _, _, cx| shell.leave_entry(cx)));
    let button = control::button("registry-install", t(label), control::Tone::Solid).py(px(4.));
    let button = match usable {
        true => button.on_click(cx.listener(move |shell, _, _, cx| install(shell, cx))),
        false => control::disabled(button),
    };
    div()
        .flex()
        .justify_end()
        .gap(px(8.))
        .child(cancel)
        .child(button)
        .into_any_element()
}

impl Shell {
    pub fn leave_entry(&mut self, cx: &mut Context<Self>) {
        self.edit_shelf(|shelf| shelf.chosen = None, cx);
        self.edit_registry(
            |registry| {
                registry.chosen = None;
                registry.excluded.clear();
            },
            cx,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plugin(kind: &str) -> RegistryPlugin {
        serde_json::from_value(serde_json::json!({
            "id": "guard", "name": "Guard", "kind": kind, "hooks": ["before-tool"],
            "skills": [{ "name": "brainstorming" }],
        }))
        .unwrap()
    }

    #[test]
    fn skills_and_packs_are_listed_under_skills_and_the_rest_under_plugins() {
        for (kind, skills) in [("skill", true), ("skills", true), ("wasm", false), ("bundle", false)] {
            assert_eq!(listed(Section::Skills, &plugin(kind)), skills, "{kind}");
            assert_eq!(listed(Section::Plugins, &plugin(kind)), !skills, "{kind}");
        }
    }

    #[test]
    fn an_entry_is_found_by_its_name_hooks_and_skills() {
        let plugin = plugin("skills");
        assert!(
            ["", " GUARD ", "before-", "brain"]
                .iter()
                .all(|query| matches(&plugin, query))
        );
        assert!(!matches(&plugin, "formatter"));
    }
}
