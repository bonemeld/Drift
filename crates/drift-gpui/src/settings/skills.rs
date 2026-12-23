//! Skills: the user's own, the open workspace's, packs from a registry and those bundles bring, each with its switch.

use std::future::Future;

use drift_engine::api::settings::SkillEnabled;
use drift_engine::config::bundles::Bundle;
use drift_engine::config::registry::RegistryPlugin;
use drift_engine::config::skills::{InstallPack, Pack, UserSkill};
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement as _, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, Window, div, prelude::FluentBuilder as _,
};

use super::panel::{self, Item};
use super::{Settings, registry, rows};
use crate::app::Shell;
use crate::design::control::{self, Tone};
use crate::design::{color, px, text_px};
use crate::engine::{Client, Error};
use crate::i18n::{t, t_with};

const FOLDER: &str = "~/.config/drift/skills";

#[derive(Default)]
pub struct Skills {
    skills: Vec<UserSkill>,
    packs: Vec<Pack>,
    bundles: Vec<Bundle>,
    /// They were read once, so an empty list means there are none.
    read: bool,
    busy: bool,
    /// The pack whose removal was asked for once.
    removing: Option<String>,
}

impl Skills {
    pub fn has_pack(&self, id: &str) -> bool {
        self.packs.iter().any(|pack| pack.id == id)
    }

    /// A pack's skills, or with none, those of no pack: the workspace's own or the user's.
    fn of(&self, pack: Option<&str>, workspace: bool) -> Vec<&UserSkill> {
        self.skills
            .iter()
            .filter(|skill| skill.pack.as_deref() == pack && (pack.is_some() || skill.workspace == workspace))
            .collect()
    }
}

/// Everything the page shows, read together.
struct Read {
    skills: Vec<UserSkill>,
    packs: Vec<Pack>,
    bundles: Vec<Bundle>,
}

async fn read(client: &Client, workspace: Option<&str>) -> Result<Read, Error> {
    Ok(Read {
        skills: client.skills(workspace).await?,
        packs: client.skill_packs().await?,
        bundles: client.bundles().await?,
    })
}

/// The switches that make every one of `skills` `on`.
fn switches(skills: &[&UserSkill], on: bool, workspace: Option<&str>) -> Vec<SkillEnabled> {
    skills
        .iter()
        .filter(|skill| skill.enabled != on)
        .map(|skill| SkillEnabled {
            path: skill.path.clone(),
            enabled: on,
            workspace: workspace.filter(|_| skill.workspace).map(str::to_string),
        })
        .collect()
}

impl Shell {
    pub fn read_skills(&mut self, cx: &mut Context<Self>) {
        self.act_on_skills(async { Ok(None) }, cx);
    }

    /// Does one thing, then reads the page again; `act` answers what to say went right.
    fn act_on_skills(
        &mut self,
        act: impl Future<Output = Result<Option<String>, Error>> + 'static,
        cx: &mut Context<Self>,
    ) {
        let (client, workspace) = (self.client.clone(), self.selected_workspace.clone());
        let Some(settings) = self.settings() else { return };
        settings.skills.busy = true;
        settings.skills.removing = None;
        let done = async move {
            let acted = act.await;
            // A change that failed part way still shows what it did change.
            Ok((acted, read(&client, workspace.as_deref()).await))
        };
        self.ask(
            done,
            |settings, (acted, read)| {
                settings.skills.busy = false;
                match acted {
                    Ok(notice) => {
                        if notice.is_some() {
                            settings.registry.close();
                        }
                        settings.notice = notice;
                    }
                    Err(error) => settings.error = Some(error.to_string()),
                }
                match read {
                    Ok(read) => {
                        settings.skills.skills = read.skills;
                        settings.skills.packs = read.packs;
                        settings.skills.bundles = read.bundles;
                        settings.skills.bundles.retain(|bundle| !bundle.skills.is_empty());
                        settings.skills.read = true;
                    }
                    Err(error) => settings.error = Some(error.to_string()),
                }
            },
            cx,
        );
    }

    fn switch_skills(&mut self, switches: Vec<SkillEnabled>, cx: &mut Context<Self>) {
        let client = self.client.clone();
        self.act_on_skills(
            async move {
                for switch in &switches {
                    client.enable_skill(switch).await?;
                }
                Ok(None)
            },
            cx,
        );
    }

    fn remove_pack(&mut self, pack: &Pack, cx: &mut Context<Self>) {
        let client = self.client.clone();
        let Some(settings) = self.settings() else { return };
        if settings.skills.removing.as_ref() != Some(&pack.id) {
            settings.skills.removing = Some(pack.id.clone());
            return cx.notify();
        }
        let (id, name) = (pack.id.clone(), pack.name.clone());
        self.act_on_skills(
            async move {
                client.remove_skill_pack(&id).await?;
                Ok(Some(t_with("drift.plugins.removed", &[("name", &name)])))
            },
            cx,
        );
    }

    /// Installs the chosen pack with the skills left on.
    fn install_pack(&mut self, cx: &mut Context<Self>) {
        let client = self.client.clone();
        let Some(settings) = self.settings() else { return };
        let Some(pack) = settings.registry.chosen.clone() else {
            return;
        };
        let chosen = chosen(&pack, settings);
        self.act_on_skills(
            async move {
                let count = chosen.len().to_string();
                let install = InstallPack {
                    id: pack.id,
                    name: pack.name.clone(),
                    archive: pack.archive,
                    subdirs: pack.subdirs,
                    source: Some(pack.source),
                    image: pack.image,
                    skills: chosen,
                    registry: pack.source_id,
                };
                client.install_skill_pack(&install).await?;
                let named = [("name", pack.name.as_str()), ("count", count.as_str())];
                Ok(Some(t_with("drift.skills.installed", &named)))
            },
            cx,
        );
    }
}

fn chosen(pack: &RegistryPlugin, settings: &Settings) -> Vec<String> {
    pack.skills
        .iter()
        .map(|skill| skill.name.clone())
        .filter(|name| !settings.registry.excluded.contains(name))
        .collect()
}

pub fn render(shell: &Shell, settings: &Settings, window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    let browse = &settings.registry;
    if let Some(pack) = &browse.chosen {
        return pack_page(shell, settings, pack, cx);
    }
    let skills = &settings.skills;
    let reload = rows::button("skills-reload", t("drift.plugins.reload"));
    let reload = match skills.busy {
        true => control::disabled(reload),
        false => reload.on_click(cx.listener(|shell, _, _, cx| shell.read_skills(cx))),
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
    let skills = &settings.skills;
    let here = shell.selected_workspace.as_deref();
    let workspace = shell
        .workspaces
        .iter()
        .find(|entry| Some(entry.info.id.as_str()) == here);
    let mut lines: Vec<AnyElement> = skills
        .of(None, false)
        .into_iter()
        .map(|skill| skill_row(skill, (None, here), skills.busy, cx))
        .collect();
    let badge = workspace.map(|entry| entry.info.name.clone());
    lines.extend(
        skills
            .of(None, true)
            .into_iter()
            .map(|skill| skill_row(skill, (badge.clone(), here), skills.busy, cx)),
    );
    if lines.is_empty() {
        lines.push(panel::plain(match skills.read {
            true => t_with("drift.skills.empty", &[("folder", FOLDER)]),
            false => t("common.loading").to_string(),
        }));
    }
    let packs: Vec<AnyElement> = skills
        .packs
        .iter()
        .map(|pack| pack_group(shell, settings, pack, cx))
        .collect();
    let bundles: Vec<AnyElement> = skills
        .bundles
        .iter()
        .map(|bundle| bundle_row(shell, bundle, cx))
        .collect();
    div()
        .flex()
        .flex_col()
        .gap(px(20.))
        .child(rows::group(t("drift.settings.skills"), lines))
        .when(!packs.is_empty(), |page| {
            page.child(rows::group(t("drift.skills.packs"), packs))
        })
        .when(!bundles.is_empty(), |page| {
            page.child(rows::group(t("drift.bundles.title"), bundles))
        })
        .into_any_element()
}

/// A skill the whole row of which switches; `badge` names the workspace it belongs to.
fn skill_row(
    skill: &UserSkill,
    (badge, workspace): (Option<String>, Option<&str>),
    busy: bool,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let switch = switches(&[skill], !skill.enabled, workspace);
    let about = (!skill.description.is_empty()).then(|| {
        div()
            .truncate()
            .child(skill.description.replace('\n', " "))
            .into_any_element()
    });
    let row = panel::item(Item {
        id: format!("skill-{}", skill.path).into(),
        title: skill.name.clone().into(),
        badges: badge
            .map(|name| rows::badge(name, color::ink_muted(), false))
            .into_iter()
            .collect(),
        lines: about.into_iter().collect(),
        actions: vec![control::toggle(format!("skill-switch-{}", skill.path), skill.enabled).into_any_element()],
    });
    let row = row.when(!skill.enabled, |row| row.opacity(0.6));
    match busy {
        true => row,
        false => row
            .cursor_pointer()
            .hover(|row| row.bg(color::raised().opacity(0.4)))
            .on_click(cx.listener(move |shell, _, _, cx| {
                let switch = switch.iter().map(|one| SkillEnabled {
                    path: one.path.clone(),
                    enabled: one.enabled,
                    workspace: one.workspace.clone(),
                });
                shell.switch_skills(switch.collect(), cx);
            })),
    }
    .into_any_element()
}

/// A pack's row, opening to its skills, with a switch for all of them faded while only some are on.
fn pack_group(shell: &Shell, settings: &Settings, pack: &Pack, cx: &mut Context<Shell>) -> AnyElement {
    let skills = &settings.skills;
    let held = skills.of(Some(&pack.id), false);
    let on = held.iter().filter(|skill| skill.enabled).count();
    let all = on == held.len();
    let id = format!("pack-{}", pack.id);
    let open = settings.unfolded.contains(id.as_str());
    let counts = [("on", on.to_string()), ("count", held.len().to_string())];
    let about = t_with(
        "drift.skills.packCount",
        &counts.each_ref().map(|(key, count)| (*key, count.as_str())),
    );

    let removed = pack.clone();
    let remove = match skills.removing.as_ref() == Some(&pack.id) {
        true => control::button(format!("{id}-remove"), t("drift.plugins.confirmRemove"), Tone::Danger),
        false => panel::icon_button(format!("{id}-remove"), "icons/trash.svg", t("drift.plugins.remove")),
    };
    let toggle = control::toggle(format!("{id}-switch"), on > 0).when(on > 0 && !all, |toggle| {
        control::hinted(toggle.opacity(0.6), t("drift.skills.mixed"))
    });
    let every = held.iter().map(|skill| skill.path.clone()).collect::<Vec<_>>();
    let (remove, toggle) = match skills.busy {
        true => (control::disabled(remove), control::disabled(toggle)),
        false => (
            remove.on_click(cx.listener(move |shell, _, _, cx| {
                cx.stop_propagation();
                shell.remove_pack(&removed, cx);
            })),
            toggle.on_click(cx.listener(move |shell, _, _, cx| {
                cx.stop_propagation();
                let switch = every.iter().map(|path| SkillEnabled {
                    path: path.clone(),
                    enabled: !all,
                    workspace: None,
                });
                shell.switch_skills(switch.collect(), cx);
            })),
        ),
    };
    let body = open.then(|| {
        let rows: Vec<AnyElement> = held
            .iter()
            .map(|skill| skill_row(skill, (None, None), skills.busy, cx))
            .collect();
        div().px(px(8.)).children(rows).into_any_element()
    });
    panel::disclosure(
        panel::Head {
            id: id.into(),
            logo: Some(shell.logo_tile(pack.image.as_deref(), (&pack.name, 36.), cx)),
            title: pack.name.clone().into(),
            description: about.into(),
            actions: vec![remove.into_any_element(), toggle.into_any_element()],
            open: Some(open),
        },
        body,
        cx,
    )
}

/// A bundle's skills are switched with the bundle.
fn bundle_row(shell: &Shell, bundle: &Bundle, cx: &mut Context<Shell>) -> AnyElement {
    let on = match bundle.enabled {
        true => bundle.skills.iter().filter(|skill| skill.enabled).count(),
        false => 0,
    };
    let (on, count) = (on.to_string(), bundle.skills.len().to_string());
    let about = t_with("drift.skills.packCount", &[("on", &on), ("count", &count)]);
    let row = panel::item(Item {
        id: format!("skills-bundle-{}", bundle.id).into(),
        title: bundle.name.clone().into(),
        badges: Vec::new(),
        lines: vec![div().child(about).into_any_element()],
        actions: Vec::new(),
    });
    div()
        .flex()
        .items_center()
        .gap(px(12.))
        .child(shell.logo_tile(bundle.image.as_deref(), (&bundle.name, 36.), cx))
        .child(row.flex_1())
        .into_any_element()
}

/// A pack before it is installed, with its skills to choose from.
fn pack_page(shell: &Shell, settings: &Settings, pack: &RegistryPlugin, cx: &mut Context<Shell>) -> AnyElement {
    let skills = &settings.skills;
    let on = chosen(pack, settings).len();
    let several = pack.skills.len() > 1;
    let folder = format!("{FOLDER}/{}", pack.id);
    let lines: Vec<AnyElement> = pack
        .skills
        .iter()
        .map(|skill| {
            let (name, on) = (skill.name.clone(), !settings.registry.excluded.contains(&skill.name));
            let toggle = several.then(|| control::toggle(format!("choose-switch-{name}"), on).into_any_element());
            let row = panel::item(Item {
                id: format!("choose-{name}").into(),
                title: name.clone().into(),
                badges: Vec::new(),
                lines: vec![div().truncate().child(skill.description.clone()).into_any_element()],
                actions: toggle.into_iter().collect(),
            });
            row.when(several, |row| {
                row.cursor_pointer()
                    .hover(|row| row.bg(color::raised().opacity(0.4)))
                    .on_click(cx.listener(move |shell, _, _, cx| {
                        shell.edit_registry(
                            |registry| {
                                if !registry.excluded.remove(&name) {
                                    registry.excluded.insert(name.clone());
                                }
                            },
                            cx,
                        );
                    }))
            })
            .when(!on, |row| row.opacity(0.6))
            .into_any_element()
        })
        .collect();
    let label = match (skills.busy, skills.has_pack(&pack.id)) {
        (true, _) => "drift.plugins.installing",
        (false, true) => "drift.skills.reinstall",
        (false, false) => "drift.plugins.install",
    };
    let (chosen_count, count) = (on.to_string(), pack.skills.len().to_string());
    let title = t_with("drift.skills.choose", &[("on", &chosen_count), ("count", &count)]);
    let every = several.then(|| choose_all(pack, on == pack.skills.len(), cx));
    div()
        .flex()
        .flex_col()
        .gap(px(16.))
        .child(registry::back("pack-back").on_click(cx.listener(|shell, _, _, cx| shell.leave_entry(cx))))
        .child(registry::heading(shell, pack, folder.clone(), cx))
        .child(rows::group_with(title, every, lines))
        .child(
            div()
                .text_size(text_px(11.5))
                .text_color(color::ink_faint())
                .child(t_with("drift.plugins.packNote", &[("folder", &folder)])),
        )
        .child(registry::install_buttons(
            label,
            on > 0 && !skills.busy,
            Shell::install_pack,
            cx,
        ))
        .into_any_element()
}

fn choose_all(pack: &RegistryPlugin, all: bool, cx: &mut Context<Shell>) -> AnyElement {
    let names: Vec<String> = pack.skills.iter().map(|skill| skill.name.clone()).collect();
    let label = if all { "drift.skills.none" } else { "drift.skills.all" };
    rows::button("choose-all", t(label))
        .on_click(cx.listener(move |shell, _, _, cx| {
            let excluded = if all { names.clone() } else { Vec::new() };
            shell.edit_registry(|registry| registry.excluded = excluded.into_iter().collect(), cx);
        }))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn skill(name: &str, pack: Option<&str>, workspace: bool, enabled: bool) -> UserSkill {
        UserSkill {
            name: name.into(),
            description: String::new(),
            path: format!("/{name}"),
            pack: pack.map(str::to_string),
            workspace,
            enabled,
        }
    }

    #[test]
    fn skills_are_grouped_by_pack_then_by_whose_they_are() {
        let skills = Skills {
            skills: vec![
                skill("mine", None, false, true),
                skill("ours", None, true, true),
                skill("packed", Some("p"), false, true),
            ],
            ..Skills::default()
        };
        let names = |held: Vec<&UserSkill>| held.iter().map(|skill| skill.name.clone()).collect::<Vec<_>>();
        assert_eq!(names(skills.of(None, false)), ["mine"]);
        assert_eq!(names(skills.of(None, true)), ["ours"]);
        assert_eq!(names(skills.of(Some("p"), false)), ["packed"]);
    }

    #[test]
    fn switching_all_changes_only_those_that_differ_and_names_the_workspace_of_its_own() {
        let (off, on, here) = (
            skill("a", None, false, false),
            skill("b", None, false, true),
            skill("c", None, true, false),
        );
        let switches = switches(&[&off, &on, &here], true, Some("w"));
        let made: Vec<_> = switches
            .iter()
            .map(|switch| (switch.path.as_str(), switch.workspace.as_deref()))
            .collect();
        assert_eq!(made, [("/a", None), ("/c", Some("w"))]);
    }
}
