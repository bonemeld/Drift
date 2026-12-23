//! Plugins: WebAssembly components and bundles, each with its switch, their settings, and installing them.

mod bundle;
mod form;

use std::future::Future;

use drift_engine::api::bundles::{BundleEnabled, PartSwitch};
use drift_engine::api::settings::{PluginConfig, PluginEnabled};
use drift_engine::config::bundles::{Bundle, BundlePartKind, InstallBundle};
use drift_engine::config::plugins::Install;
use drift_engine::config::registry::{PluginKind, RegistryPlugin};
use drift_engine::hook::PluginInfo;
use gpui_kit::{
    AnyElement, Context, Div, FontWeight, IntoElement as _, ParentElement as _, Stateful,
    StatefulInteractiveElement as _, Styled as _, Window, div,
};
use serde_json::Value;

use super::panel::{self, Item};
use super::{Section, Settings, registry, rows};
use crate::app::Shell;
use crate::design::control::{self, Tone};
use crate::design::{color, px, text_px, type_};
use crate::engine::{Client, Error};
use crate::i18n::{find, t, t_with};
use form::Form;

pub use bundle::{elsewhere, skills_on};

const CONFIG: &str = "~/.config/drift/drift.json";

#[derive(Default)]
pub struct Plugins {
    plugins: Vec<PluginInfo>,
    pub bundles: Vec<Bundle>,
    /// They were read once, so an empty list means there are none.
    read: bool,
    busy: bool,
    /// The plugin, by path, or bundle, by id, whose removal was asked for once.
    removing: Option<String>,
    /// The bundle whose page is shown.
    open: Option<String>,
    /// The values being typed: for the plugin at `editing`, else for the registry entry being installed.
    form: Option<Form>,
    editing: Option<PluginInfo>,
}

impl Plugins {
    /// Back to the list.
    pub fn close(&mut self) {
        self.open = None;
        self.form = None;
        self.editing = None;
        self.removing = None;
    }

    /// The plugin or bundle whose page is shown.
    pub fn page(&self) -> Option<String> {
        let editing = self.editing.as_ref().map(|plugin| plugin.path.clone());
        editing.or_else(|| self.open.clone())
    }

    pub fn has(&self, plugin: &RegistryPlugin) -> bool {
        match plugin.kind {
            PluginKind::Bundle => self.bundles.iter().any(|bundle| bundle.id == plugin.id),
            _ => self.plugins.iter().any(|held| held.path == path(&plugin.id)),
        }
    }
}

/// The drift.json entry of a plugin installed from a registry.
fn path(id: &str) -> String {
    format!("plugins/{id}.wasm")
}

/// What a finished change leaves to show.
#[derive(Default)]
struct Done {
    notice: Option<String>,
    /// The bundle to open.
    open: Option<String>,
}

impl Done {
    fn said(notice: String) -> Self {
        Self {
            notice: Some(notice),
            open: None,
        }
    }
}

async fn read(client: &Client) -> Result<(Vec<PluginInfo>, Vec<Bundle>), Error> {
    Ok((client.plugins().await?, client.bundles().await?))
}

fn install_component(plugin: RegistryPlugin, config: Value) -> Install {
    Install {
        id: plugin.id,
        url: plugin.download,
        sha256: plugin.sha256,
        config,
        registry: plugin.source_id,
    }
}

/// Values left empty are not sent, so the header or variable using one is dropped.
fn install_bundle(plugin: RegistryPlugin, config: serde_json::Map<String, Value>) -> InstallBundle {
    let typed = config.into_iter().filter_map(|(name, value)| {
        let value = value.as_str().unwrap_or_default().to_string();
        (!value.is_empty()).then_some((name, value))
    });
    InstallBundle {
        id: plugin.id,
        name: plugin.name,
        version: plugin.version,
        archive: plugin.archive,
        path: plugin.path,
        source: Some(plugin.source),
        image: plugin.image,
        values: typed.collect(),
        registry: plugin.source_id,
        sha256: Some(plugin.sha256).filter(|hash| !hash.is_empty()),
    }
}

impl Shell {
    pub fn read_plugins(&mut self, cx: &mut Context<Self>) {
        self.act_on_plugins(async { Ok(Done::default()) }, cx);
    }

    /// Does one thing, then reads the page again.
    fn act_on_plugins(&mut self, act: impl Future<Output = Result<Done, Error>> + 'static, cx: &mut Context<Self>) {
        let client = self.client.clone();
        let Some(settings) = self.settings() else { return };
        settings.plugins.busy = true;
        settings.plugins.removing = None;
        let done = async move {
            let acted = act.await;
            Ok((acted, read(&client).await))
        };
        self.ask(
            done,
            |settings, (acted, read)| {
                settings.plugins.busy = false;
                match acted {
                    Ok(done) => {
                        if done.notice.is_some() {
                            settings.registry.close();
                            settings.plugins.close();
                        }
                        settings.notice = done.notice;
                        settings.plugins.open = done.open.or(settings.plugins.open.take());
                    }
                    Err(error) => settings.error = Some(error.to_string()),
                }
                match read {
                    Ok((plugins, bundles)) => {
                        settings.plugins.plugins = plugins;
                        settings.plugins.bundles = bundles;
                        settings.plugins.read = true;
                    }
                    Err(error) => settings.error = Some(error.to_string()),
                }
            },
            cx,
        );
    }

    fn reload_plugins(&mut self, cx: &mut Context<Self>) {
        let client = self.client.clone();
        self.act_on_plugins(
            async move {
                client.reload_plugins().await?;
                Ok(Done::default())
            },
            cx,
        );
    }

    /// Whether removing `id` was asked for a second time; the first only asks.
    fn removes(&mut self, id: &str, cx: &mut Context<Self>) -> bool {
        let Some(settings) = self.settings() else { return false };
        let sure = settings.plugins.removing.as_deref() == Some(id);
        settings.plugins.removing = (!sure).then(|| id.to_string());
        cx.notify();
        sure
    }

    fn remove_plugin(&mut self, plugin: &PluginInfo, cx: &mut Context<Self>) {
        if !self.removes(&plugin.path, cx) {
            return;
        }
        let (client, path, name) = (self.client.clone(), plugin.path.clone(), plugin.name.clone());
        self.act_on_plugins(
            async move {
                client.remove_plugin(&path).await?;
                Ok(Done::said(t_with("drift.plugins.removed", &[("name", &name)])))
            },
            cx,
        );
    }

    fn remove_bundle(&mut self, id: &str, name: &str, cx: &mut Context<Self>) {
        if !self.removes(id, cx) {
            return;
        }
        let (client, id, name) = (self.client.clone(), id.to_string(), name.to_string());
        self.act_on_plugins(
            async move {
                client.remove_bundle(&id).await?;
                Ok(Done::said(t_with("drift.plugins.removed", &[("name", &name)])))
            },
            cx,
        );
    }

    fn enable_plugin(&mut self, path: String, enabled: bool, cx: &mut Context<Self>) {
        let client = self.client.clone();
        self.act_on_plugins(
            async move {
                client.enable_plugin(&PluginEnabled { path, enabled }).await?;
                Ok(Done::default())
            },
            cx,
        );
    }

    fn enable_bundle(&mut self, id: String, enabled: bool, cx: &mut Context<Self>) {
        let client = self.client.clone();
        self.act_on_plugins(
            async move {
                client.enable_bundle(&BundleEnabled { id, enabled }).await?;
                Ok(Done::default())
            },
            cx,
        );
    }

    fn enable_part(
        &mut self,
        id: String,
        (kind, name): (BundlePartKind, String),
        enabled: bool,
        cx: &mut Context<Self>,
    ) {
        let client = self.client.clone();
        let switch = PartSwitch {
            id,
            kind,
            name,
            enabled,
        };
        self.act_on_plugins(
            async move {
                client.enable_bundle_part(&switch).await?;
                Ok(Done::default())
            },
            cx,
        );
    }

    fn edit_plugin(&mut self, plugin: PluginInfo, cx: &mut Context<Self>) {
        if let Some(settings) = self.settings() {
            settings.error = None;
            settings.notice = None;
            settings.plugins.form = Some(Form::declared(&plugin.path, &plugin.settings, &plugin.config));
            settings.plugins.editing = Some(plugin);
        }
        cx.notify();
    }

    fn close_plugin_page(&mut self, cx: &mut Context<Self>) {
        if let Some(settings) = self.settings() {
            settings.error = None;
            settings.plugins.close();
        }
        cx.notify();
    }

    /// Shows what a registry entry is, with a form for whatever it asks.
    pub fn choose_entry(&mut self, plugin: RegistryPlugin, cx: &mut Context<Self>) {
        if let Some(settings) = self.settings() {
            settings.error = None;
            settings.plugins.form = Some(Form::asked(&plugin));
            settings.registry.chosen = Some(plugin);
        }
        cx.notify();
    }

    /// Opens a bundle's page from another section.
    pub fn manage_bundle(&mut self, id: &str, cx: &mut Context<Self>) {
        self.show_section(Section::Plugins, cx);
        if let Some(settings) = self.settings() {
            settings.plugins.open = Some(id.to_string());
        }
    }

    /// What the form holds, or nothing once it said what is wrong with it.
    fn typed_config(&mut self, cx: &mut Context<Self>) -> Option<serde_json::Map<String, Value>> {
        let config = self.settings()?.plugins.form.as_ref()?.config();
        config.map_err(|error| self.settings_error(error, cx)).ok()
    }

    fn save_plugin(&mut self, cx: &mut Context<Self>) {
        let Some(config) = self.typed_config(cx) else { return };
        let client = self.client.clone();
        let Some(plugin) = self.settings().and_then(|settings| settings.plugins.editing.clone()) else {
            return;
        };
        self.act_on_plugins(
            async move {
                let change = PluginConfig {
                    path: plugin.path,
                    config: Value::Object(config),
                };
                client.configure_plugin(&change).await?;
                Ok(Done::said(t_with("drift.plugins.saved", &[("name", &plugin.name)])))
            },
            cx,
        );
    }

    fn install_entry(&mut self, cx: &mut Context<Self>) {
        let Some(config) = self.typed_config(cx) else { return };
        let client = self.client.clone();
        let Some(plugin) = self.settings().and_then(|settings| settings.registry.chosen.clone()) else {
            return;
        };
        self.act_on_plugins(
            async move {
                let (id, name) = (plugin.id.clone(), plugin.name.clone());
                if plugin.kind == PluginKind::Bundle {
                    client.install_bundle(&install_bundle(plugin, config)).await?;
                    return Ok(Done {
                        notice: Some(t_with("drift.bundles.installed", &[("name", &name)])),
                        open: Some(id),
                    });
                }
                let install = install_component(plugin, Value::Object(config));
                client.install_plugin(&install).await?;
                Ok(Done::said(t_with("drift.plugins.installed.one", &[("name", &name)])))
            },
            cx,
        );
    }
}

pub fn render(shell: &Shell, settings: &Settings, window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    let (browse, plugins) = (&settings.registry, &settings.plugins);
    if let Some(plugin) = &browse.chosen {
        return entry_page(shell, settings, plugin, window, cx);
    }
    if let (Some(plugin), Some(form)) = (&plugins.editing, &plugins.form) {
        return edit_page(shell, settings, (plugin, form), window, cx);
    }
    let open = plugins.open.as_ref().filter(|_| !browse.open);
    if let Some(bundle) = open.and_then(|id| plugins.bundles.iter().find(|bundle| bundle.id == *id)) {
        return bundle::page(shell, settings, bundle, cx);
    }
    let reload = rows::button("plugins-reload", t("drift.plugins.reload"));
    let reload = match plugins.busy {
        true => control::disabled(reload),
        false => reload.on_click(cx.listener(|shell, _, _, cx| shell.reload_plugins(cx))),
    };
    let action = (!browse.open).then(|| reload.into_any_element());
    let tabs = registry::tabs(browse.open, action, cx);
    let body = match browse.open {
        true => registry::render(shell, settings, window, cx),
        false => installed(shell, settings, cx),
    };
    div().child(tabs).child(body).into_any_element()
}

fn installed(shell: &Shell, settings: &Settings, cx: &mut Context<Shell>) -> AnyElement {
    let plugins = &settings.plugins;
    let mut lines: Vec<AnyElement> = plugins
        .bundles
        .iter()
        .map(|bundle| bundle::row(shell, plugins, bundle, cx))
        .collect();
    lines.extend(
        plugins
            .plugins
            .iter()
            .map(|plugin| plugin_row(shell, settings, plugin, cx)),
    );
    if lines.is_empty() {
        lines.push(panel::plain(match plugins.read {
            true => t_with("drift.plugins.empty", &[("path", CONFIG)]),
            false => t("drift.plugins.loading").to_string(),
        }));
    }
    rows::group(t("drift.settings.plugins"), lines)
}

/// The logo a registry gives an installed plugin.
fn known<'a>(settings: &'a Settings, plugin: &PluginInfo) -> Option<&'a RegistryPlugin> {
    settings
        .registry
        .offered()
        .find(|offered| path(&offered.id) == plugin.path)
}

/// Remove, which asks once more before it does; the caller adds what a click does.
fn remove_button(plugins: &Plugins, id: &str) -> Stateful<Div> {
    match plugins.removing.as_deref() == Some(id) {
        true => control::button(
            format!("plugin-remove-{id}"),
            t("drift.plugins.confirmRemove"),
            Tone::Danger,
        ),
        false => panel::icon_button(
            format!("plugin-remove-{id}"),
            "icons/trash.svg",
            t("drift.plugins.remove"),
        ),
    }
}

/// `button` doing `act`, or faded while something else is being done.
fn acting(
    button: Stateful<Div>,
    busy: bool,
    act: impl Fn(&mut Shell, &mut Context<Shell>) + 'static,
    cx: &mut Context<Shell>,
) -> AnyElement {
    match busy {
        true => control::disabled(button),
        false => button.on_click(cx.listener(move |shell, _, _, cx| {
            cx.stop_propagation();
            act(shell, cx);
        })),
    }
    .into_any_element()
}

fn plugin_row(shell: &Shell, settings: &Settings, plugin: &PluginInfo, cx: &mut Context<Shell>) -> AnyElement {
    let (plugins, enabled) = (&settings.plugins, plugin.enabled);
    let (says, ink) = match (&plugin.error, enabled) {
        (_, false) => (t("drift.plugins.off").to_string(), color::ink_faint()),
        (Some(error), true) => (error.clone(), color::danger()),
        (None, true) => (t("drift.plugins.loaded").to_string(), color::ok()),
    };
    let able: Vec<&str> = plugin
        .capabilities
        .iter()
        .map(|name| find(&format!("drift.plugins.capability.{name}")).unwrap_or(name))
        .collect();
    let about = div()
        .flex()
        .flex_wrap()
        .gap_x(px(8.))
        .child(div().min_w_0().text_color(ink).child(says))
        .children((!able.is_empty()).then(|| div().text_color(color::ink_muted()).child(able.join(" \u{b7} "))))
        .child(div().font_family(type_::code_font()).child(plugin.path.clone()));

    let (removed, edited, switched) = (plugin.clone(), plugin.clone(), plugin.path.clone());
    let remove = remove_button(plugins, &plugin.path);
    let mut actions = vec![acting(
        remove,
        plugins.busy,
        move |shell, cx| shell.remove_plugin(&removed, cx),
        cx,
    )];
    if !plugin.settings.is_empty() {
        let edit = panel::icon_button(
            format!("plugin-edit-{}", plugin.path),
            "icons/square-pen.svg",
            t("common.edit"),
        );
        let act = move |shell: &mut Shell, cx: &mut Context<Shell>| shell.edit_plugin(edited.clone(), cx);
        actions.push(acting(edit, plugins.busy, act, cx));
    }
    let toggle = control::toggle(format!("plugin-switch-{}", plugin.path), enabled);
    let act = move |shell: &mut Shell, cx: &mut Context<Shell>| shell.enable_plugin(switched.clone(), !enabled, cx);
    actions.push(acting(toggle, plugins.busy, act, cx));
    let image = known(settings, plugin).and_then(|known| known.image.as_deref());
    panel::item(Item {
        id: format!("plugin-{}", plugin.path).into(),
        logo: Some(shell.logo_tile(image, (&plugin.name, 36.), cx)),
        title: plugin.name.clone().into(),
        badges: Vec::new(),
        lines: vec![about.into_any_element()],
        actions,
    })
    .into_any_element()
}

fn page(parts: Vec<AnyElement>) -> AnyElement {
    div().flex().flex_col().gap(px(16.)).children(parts).into_any_element()
}

/// An installed plugin's settings.
fn edit_page(
    shell: &Shell,
    settings: &Settings,
    (plugin, form): (&PluginInfo, &Form),
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let known = known(settings, plugin);
    let image = known.and_then(|known| known.image.as_deref());
    let about = known.map(|known| {
        div()
            .mt(px(8.))
            .text_color(color::ink_muted())
            .child(known.description.clone())
    });
    let head = div()
        .flex()
        .gap(px(12.))
        .text_size(text_px(12.))
        .child(shell.logo_tile(image, (&plugin.name, 48.), cx))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .text_size(text_px(15.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(plugin.name.clone()),
                )
                .child(
                    div()
                        .font_family(type_::code_font())
                        .text_color(color::ink_faint())
                        .child(plugin.path.clone()),
                )
                .children(about),
        );
    let cancel = rows::button("plugin-cancel", t("common.cancel"))
        .on_click(cx.listener(|shell, _, _, cx| shell.close_plugin_page(cx)));
    let label = if settings.plugins.busy {
        "drift.plugins.saving"
    } else {
        "common.save"
    };
    let save = control::button("plugin-save", t(label), Tone::Solid).py(px(4.));
    let save = acting(save, settings.plugins.busy, Shell::save_plugin, cx);
    let buttons = div().flex().justify_end().gap(px(8.)).child(cancel).child(save);
    let mut parts = vec![
        registry::back("plugin-back")
            .on_click(cx.listener(|shell, _, _, cx| shell.close_plugin_page(cx)))
            .into_any_element(),
        head.into_any_element(),
    ];
    parts.extend(form::render(form, window, cx));
    parts.push(buttons.into_any_element());
    page(parts)
}

/// A registry entry before it is installed.
fn entry_page(
    shell: &Shell,
    settings: &Settings,
    plugin: &RegistryPlugin,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let bundled = plugin.kind == PluginKind::Bundle;
    let place = match bundled {
        true => format!("~/.config/drift/bundles/{}/", plugin.id),
        false => path(&plugin.id),
    };
    let mut parts = vec![
        registry::back("entry-back")
            .on_click(cx.listener(|shell, _, _, cx| shell.leave_entry(cx)))
            .into_any_element(),
        registry::heading(shell, plugin, place.clone(), cx),
    ];
    if let Some(contents) = plugin.contents.as_ref().filter(|_| bundled) {
        parts.extend(bundle::contents(contents));
    } else {
        parts.push(
            div()
                .flex()
                .flex_wrap()
                .gap(px(4.))
                .children(registry::badges(plugin))
                .into_any_element(),
        );
    }
    if let Some(form) = settings.plugins.form.as_ref().filter(|form| !form.is_empty()) {
        let note = if bundled {
            "drift.bundles.valuesHint"
        } else {
            "drift.plugins.configNote"
        };
        parts.push(panel::plain(t(note)));
        parts.extend(form::render(form, window, cx));
    }
    let (has, busy) = (settings.plugins.has(plugin), settings.plugins.busy);
    let label = match (busy, has) {
        (true, _) => "drift.plugins.installing",
        (false, true) if bundled => "drift.skills.reinstall",
        (false, true) => "drift.plugins.installedLabel",
        (false, false) => "drift.plugins.install",
    };
    if bundled {
        parts.push(panel::plain(t_with("drift.bundles.note", &[("folder", &place)])));
    }
    let usable = !busy && (bundled || !has);
    parts.push(registry::install_buttons(label, usable, Shell::install_entry, cx));
    page(parts)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn entry(kind: &str) -> RegistryPlugin {
        serde_json::from_value(json!({ "id": "guard", "name": "Guard", "kind": kind })).unwrap()
    }

    #[test]
    fn an_entry_is_installed_by_its_path_or_as_a_bundle_by_its_id() {
        let plugin = json!({ "name": "guard", "path": "plugins/guard.wasm", "enabled": true });
        let plugins = Plugins {
            plugins: vec![serde_json::from_value(plugin).unwrap()],
            ..Plugins::default()
        };
        assert!(plugins.has(&entry("wasm")));
        assert!(!plugins.has(&entry("bundle")));
    }

    #[test]
    fn a_bundle_is_sent_only_the_values_typed_and_no_empty_hash() {
        let typed = json!({ "TOKEN": "t", "HOST": "" });
        let install = install_bundle(entry("bundle"), typed.as_object().cloned().unwrap());
        assert_eq!(
            install.values.into_iter().collect::<Vec<_>>(),
            [("TOKEN".to_string(), "t".to_string())]
        );
        assert_eq!(install.sha256, None);
    }
}
