//! A bundle: a Claude Code plugin whose skills, agents, commands, MCP servers and programs came together. Its row, its page
//! with a switch for every part, and what one in a registry holds.

use drift_engine::config::bundles::{Bundle, BundlePart, BundlePartKind};
use drift_engine::config::registry::{BundleContents, RegistryPart};
use gpui_kit::{
    AnyElement, Context, FontWeight, InteractiveElement as _, IntoElement as _, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, div, prelude::FluentBuilder as _,
};

use super::{Plugins, acting, page as stacked, remove_button};
use crate::app::Shell;
use crate::design::{color, control, corner_px, px, text_px};
use crate::i18n::{t, t_with};
use crate::settings::panel::{self, Item};
use crate::settings::{Settings, mcp, registry, rows};

/// How many of each kind of part it holds, on one line.
fn summary(bundle: &Bundle) -> String {
    let counts = [
        ("drift.bundles.section.skills", bundle.skills.len()),
        ("drift.bundles.section.agents", bundle.agents.len()),
        ("drift.bundles.section.commands", bundle.commands.len()),
        ("drift.bundles.section.servers", bundle.servers.len()),
        ("drift.bundles.section.programs", bundle.programs.len()),
    ];
    counts
        .into_iter()
        .filter(|(_, count)| *count > 0)
        .map(|(key, count)| format!("{} {count}", t(key)))
        .collect::<Vec<_>>()
        .join(" \u{b7} ")
}

fn badge() -> AnyElement {
    rows::badge(t("drift.bundles.badge"), color::accent(), true)
}

/// Remove and the one switch for all of it.
fn actions(plugins: &Plugins, bundle: &Bundle, cx: &mut Context<Shell>) -> Vec<AnyElement> {
    let (id, name, enabled) = (bundle.id.clone(), bundle.name.clone(), bundle.enabled);
    let switched = id.clone();
    let remove = acting(
        remove_button(plugins, &bundle.id),
        plugins.busy,
        move |shell, cx| shell.remove_bundle(&id, &name, cx),
        cx,
    );
    let toggle = acting(
        control::toggle(format!("bundle-switch-{}", bundle.id), enabled),
        plugins.busy,
        move |shell, cx| shell.enable_bundle(switched.clone(), !enabled, cx),
        cx,
    );
    vec![remove, toggle]
}

/// A bundle in the installed list, opening its page.
pub fn row(shell: &Shell, plugins: &Plugins, bundle: &Bundle, cx: &mut Context<Shell>) -> AnyElement {
    let (says, ink) = match bundle.enabled {
        true => ("drift.plugins.loaded", color::ok()),
        false => ("drift.plugins.off", color::ink_faint()),
    };
    let about = div()
        .flex()
        .gap(px(8.))
        .child(div().text_color(ink).child(t(says)))
        .child(div().truncate().child(summary(bundle)));
    let id = bundle.id.clone();
    panel::item(Item {
        id: format!("bundle-{id}").into(),
        logo: Some(shell.logo_tile(bundle.image.as_deref(), (&bundle.name, 36.), cx)),
        title: bundle.name.clone().into(),
        badges: vec![badge()],
        lines: vec![about.into_any_element()],
        actions: actions(plugins, bundle, cx),
    })
    .cursor_pointer()
    .hover(|row| row.bg(color::raised().opacity(0.4)))
    .on_click(cx.listener(move |shell, _, _, cx| {
        if let Some(settings) = shell.settings() {
            settings.plugins.open = Some(id.clone());
        }
        cx.notify();
    }))
    .into_any_element()
}

fn small(text: impl Into<SharedString>) -> AnyElement {
    div()
        .text_size(text_px(11.5))
        .text_color(color::ink_faint())
        .child(text.into())
        .into_any_element()
}

/// One bundle: its switch at the top, then one for every part it brought.
pub fn page(shell: &Shell, settings: &Settings, bundle: &Bundle, cx: &mut Context<Shell>) -> AnyElement {
    let plugins = &settings.plugins;
    let title = div()
        .flex()
        .items_center()
        .gap(px(8.))
        .child(
            div()
                .text_size(text_px(15.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(bundle.name.clone()),
        )
        .child(badge());
    let head = div()
        .flex()
        .items_center()
        .gap(px(12.))
        .child(shell.logo_tile(bundle.image.as_deref(), (&bundle.name, 48.), cx))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(title)
                .child(small(bundle.version.clone()))
                .child(small(bundle.root.clone())),
        )
        .children(actions(plugins, bundle, cx));
    let back = registry::back("bundle-back").on_click(cx.listener(|shell, _, _, cx| shell.close_plugin_page(cx)));
    let mut parts = vec![back.into_any_element(), head.into_any_element()];
    if !bundle.enabled {
        parts.push(off_note());
    }
    let kinds = [
        ("drift.bundles.section.skills", BundlePartKind::Skill, &bundle.skills),
        ("drift.bundles.section.agents", BundlePartKind::Agent, &bundle.agents),
        (
            "drift.bundles.section.commands",
            BundlePartKind::Command,
            &bundle.commands,
        ),
    ];
    for (title, kind, held) in kinds {
        let lines: Vec<AnyElement> = held
            .iter()
            .map(|part| part_row(settings, bundle, (kind, part), cx))
            .collect();
        parts.extend(section(title, lines));
    }
    let servers = bundle.servers.iter();
    let servers = servers
        .map(|server| server_row(shell, settings, bundle, server, cx))
        .collect();
    parts.extend(section("drift.bundles.section.servers", servers));
    if !bundle.programs.is_empty() {
        let programs = BundlePart {
            name: String::new(),
            description: bundle.programs.join(", "),
            enabled: bundle.programs_enabled,
        };
        let line = part_row(settings, bundle, (BundlePartKind::Programs, &programs), cx);
        parts.extend(section("drift.bundles.section.programs", vec![line]));
        parts.push(small(t("drift.bundles.programsNote")));
    }
    parts.extend(hooks(&bundle.hooks));
    stacked(parts)
}

fn off_note() -> AnyElement {
    div()
        .rounded(corner_px(6.))
        .border_1()
        .border_color(color::edge_strong())
        .px(px(12.))
        .py(px(8.))
        .text_size(text_px(12.))
        .text_color(color::ink_muted())
        .child(t("drift.bundles.offNote"))
        .into_any_element()
}

fn section(title: &'static str, lines: Vec<AnyElement>) -> Option<AnyElement> {
    (!lines.is_empty()).then(|| rows::group(t(title), lines))
}

/// The events its hooks run on in Claude Code, which Drift never runs.
fn hooks(events: &[String]) -> Vec<AnyElement> {
    if events.is_empty() {
        return Vec::new();
    }
    let badges = events
        .iter()
        .map(|event| rows::badge(event.clone(), color::ink_muted(), false));
    let badges = div().flex().flex_wrap().gap(px(4.)).py(px(8.)).children(badges);
    vec![
        rows::group(t("drift.bundles.section.hooks"), [badges.into_any_element()]),
        small(t("drift.bundles.hooksNote")),
    ]
}

/// A part's own switch.
fn part_toggle(
    plugins: &Plugins,
    bundle: &Bundle,
    (kind, name, on): (BundlePartKind, &str, bool),
    cx: &mut Context<Shell>,
) -> AnyElement {
    let (id, part) = (bundle.id.clone(), name.to_string());
    acting(
        control::toggle(format!("part-switch-{kind:?}-{name}"), on),
        plugins.busy,
        move |shell, cx| shell.enable_part(id.clone(), (kind, part.clone()), !on, cx),
        cx,
    )
}

fn part_row(
    settings: &Settings,
    bundle: &Bundle,
    (kind, part): (BundlePartKind, &BundlePart),
    cx: &mut Context<Shell>,
) -> AnyElement {
    let title = match kind {
        BundlePartKind::Programs => t("drift.bundles.programsSwitch").to_string(),
        _ => part.name.clone(),
    };
    let about = (!part.description.is_empty()).then(|| {
        div()
            .truncate()
            .child(part.description.replace('\n', " "))
            .into_any_element()
    });
    panel::item(Item {
        id: format!("part-{kind:?}-{}", part.name).into(),
        logo: None,
        title: title.into(),
        badges: Vec::new(),
        lines: about.into_iter().collect(),
        actions: vec![part_toggle(
            &settings.plugins,
            bundle,
            (kind, &part.name, part.enabled),
            cx,
        )],
    })
    .when(!part.enabled || !bundle.enabled, |row| row.opacity(0.6))
    .into_any_element()
}

/// A bundle's MCP server with its state, and sign-in when it asks for one.
fn server_row(
    shell: &Shell,
    settings: &Settings,
    bundle: &Bundle,
    part: &drift_engine::config::bundles::BundleServer,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let server = settings.mcp.server(&part.server);
    let state = server.map(|server| {
        let (says, ink) = mcp::status(server, false, shell.selected_workspace.as_deref());
        div().text_color(ink).child(says).into_any_element()
    });
    let mut actions = Vec::new();
    if server.is_some_and(|server| server.needs_sign_in) {
        let button = rows::button(format!("bundle-sign-in-{}", part.server), t("drift.mcp.signIn"));
        let name = part.server.clone();
        let act = move |shell: &mut Shell, cx: &mut Context<Shell>| shell.sign_in_mcp(name.clone(), cx);
        actions.push(acting(button, settings.plugins.busy, act, cx));
    }
    let switch = (BundlePartKind::Server, part.name.as_str(), part.enabled);
    actions.push(part_toggle(&settings.plugins, bundle, switch, cx));
    panel::item(Item {
        id: format!("part-server-{}", part.name).into(),
        logo: None,
        title: part.name.clone().into(),
        badges: Vec::new(),
        lines: state.into_iter().collect(),
        actions,
    })
    .when(!part.enabled || !bundle.enabled, |row| row.opacity(0.6))
    .into_any_element()
}

/// Whether installing it puts something on this computer that runs: programs, or a server Drift starts itself.
fn runs_code(contents: &BundleContents) -> bool {
    !contents.programs.is_empty() || contents.servers.iter().any(|server| server.transport == "stdio")
}

/// What a registry's bundle holds.
pub fn contents(contents: &BundleContents) -> Vec<AnyElement> {
    let mut parts = Vec::new();
    if runs_code(contents) {
        parts.push(registry::note(t("drift.bundles.runsCode")));
    }
    let list = |held: &[RegistryPart]| held.iter().map(|part| listed(&part.name, &part.description)).collect();
    parts.extend(section("drift.bundles.section.skills", list(&contents.skills)));
    parts.extend(section("drift.bundles.section.agents", list(&contents.agents)));
    parts.extend(section("drift.bundles.section.commands", list(&contents.commands)));
    let servers = contents.servers.iter();
    let servers = servers.map(|server| listed(&server.name, &server.transport)).collect();
    parts.extend(section("drift.bundles.section.servers", servers));
    let programs = contents.programs.iter().map(|program| listed(program, "")).collect();
    parts.extend(section("drift.bundles.section.programs", programs));
    parts.extend(hooks(&contents.hooks));
    parts
}

fn listed(name: &str, about: &str) -> AnyElement {
    let about = (!about.is_empty()).then(|| div().truncate().child(about.replace('\n', " ")).into_any_element());
    panel::item(Item {
        id: format!("holds-{name}").into(),
        logo: None,
        title: name.to_string().into(),
        badges: Vec::new(),
        lines: about.into_iter().collect(),
        actions: Vec::new(),
    })
    .into_any_element()
}

/// A bundle on another section's page, which its own page switches: what of it is there, and the way to that page.
pub fn elsewhere(shell: &Shell, bundle: &Bundle, about: String, cx: &mut Context<Shell>) -> AnyElement {
    let id = bundle.id.clone();
    let manage = rows::button(format!("bundle-manage-{id}"), t("drift.bundles.manage"))
        .on_click(cx.listener(move |shell, _, _, cx| shell.manage_bundle(&id, cx)));
    panel::item(Item {
        id: format!("elsewhere-{}", bundle.id).into(),
        logo: Some(shell.logo_tile(bundle.image.as_deref(), (&bundle.name, 36.), cx)),
        title: bundle.name.clone().into(),
        badges: Vec::new(),
        lines: vec![div().child(about).into_any_element()],
        actions: vec![manage.into_any_element()],
    })
    .into_any_element()
}

/// How many of a bundle's skills are on.
pub fn skills_on(bundle: &Bundle) -> String {
    let on = match bundle.enabled {
        true => bundle.skills.iter().filter(|skill| skill.enabled).count(),
        false => 0,
    };
    let (on, count) = (on.to_string(), bundle.skills.len().to_string());
    t_with("drift.skills.packCount", &[("on", &on), ("count", &count)])
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn programs_and_servers_drift_starts_are_said_to_run_code() {
        let runs = |held: serde_json::Value| runs_code(&serde_json::from_value(held).unwrap());
        assert!(runs(json!({ "programs": ["tool"] })));
        assert!(runs(json!({ "servers": [{ "name": "db", "type": "stdio" }] })));
        assert!(!runs(
            json!({ "servers": [{ "name": "db", "type": "http" }], "skills": [{ "name": "a" }] })
        ));
    }
}
