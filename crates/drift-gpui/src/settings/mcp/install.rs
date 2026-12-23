//! A registry entry's page: what the server is, the ways it can run, and boxes for what the chosen one asks.

use std::rc::Rc;

use drift_engine::mcp::directory::{Field, InstallKind, InstallOption};
use gpui_kit::{
    AnyElement, Context, FontWeight, IntoElement as _, ParentElement as _, StatefulInteractiveElement as _,
    Styled as _, Window, div,
};

use super::Done;
use super::directory::{Chosen, byline, kind_name};
use crate::app::Shell;
use crate::design::{color, px, text_px};
use crate::i18n::{t, t_with};
use crate::settings::fields::{self, Look};
use crate::settings::registry::{self, Heading};
use crate::settings::{Settings, panel, rows};

impl Shell {
    fn edit_install(&mut self, edit: impl FnOnce(&mut Chosen), cx: &mut Context<Self>) {
        self.edit_shelf(
            |shelf| {
                if let Some(chosen) = &mut shelf.chosen {
                    edit(chosen);
                }
            },
            cx,
        );
    }

    /// Adds the chosen server as its page says, and opens its sign-in when it wants one.
    fn install_mcp(&mut self, cx: &mut Context<Self>) {
        let (client, workspace) = (self.client.clone(), self.selected_workspace.clone());
        let Some(settings) = self.settings() else { return };
        let Some(chosen) = &settings.mcp.shelf.chosen else {
            return;
        };
        let Some(config) = chosen.option().build(&chosen.typed) else {
            return;
        };
        let server = &chosen.entry.server;
        let (name, shown) = (server.install_name(), server.shown_name().to_string());
        if let Some(image) = server.image.clone() {
            let name = name.clone();
            self.prefs.update(|prefs| drop(prefs.mcp_logos.insert(name, image)));
        }
        self.act_on_mcp(
            &name.clone(),
            async move {
                let saved = client
                    .save_mcp(&name, &config, (true, true, workspace.as_deref()))
                    .await?;
                let page = match saved.needs_sign_in {
                    true => Some(client.sign_in_mcp(&name).await?.url),
                    false => None,
                };
                let says = match page.is_some() {
                    true => "drift.mcp.signInOpened",
                    false => "drift.mcp.installed",
                };
                Ok(Done {
                    notice: Some(t_with(says, &[("name", &shown)])),
                    page,
                    installed: true,
                })
            },
            cx,
        );
    }
}

pub fn render(
    shell: &Shell,
    settings: &Settings,
    chosen: &Chosen,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let server = &chosen.entry.server;
    let installed = settings.mcp.server(&server.install_name()).is_some();
    let busy = settings.mcp.busy.is_some();
    let ready = chosen.option().build(&chosen.typed).is_some();
    let links = [
        (t("drift.mcp.registry.repository"), server.repository.clone()),
        (t("drift.mcp.registry.website"), server.website.clone()),
    ];
    let heading = registry::heading_of(
        shell,
        Heading {
            image: server.image.as_deref(),
            name: server.shown_name(),
            by: byline(server),
            about: server.description.clone(),
            links: links
                .into_iter()
                .filter_map(|(label, url)| Some((label, url?)))
                .collect(),
            note: server.name.clone(),
        },
        cx,
    );
    let topics = server.topics.iter().take(8);
    let topics = topics.map(|topic| rows::badge(topic.clone(), color::ink_muted(), false));
    let label = match (installed, busy) {
        (true, _) => "drift.mcp.installedLabel",
        (false, true) => "drift.mcp.registry.installing",
        (false, false) => "drift.mcp.install",
    };
    let option = chosen.option();
    let boxes: Vec<AnyElement> = option
        .fields
        .iter()
        .map(|field| ask(chosen, field, window, cx))
        .collect();
    let secrets = option.fields.iter().any(|field| field.secret);
    let mut parts = vec![panel::plain(explained(option))];
    parts.push(
        div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .px(px(4.))
            .children(boxes)
            .into_any_element(),
    );
    if secrets {
        parts.push(panel::plain(t("drift.mcp.registry.secretNote")));
    }
    let ways = (chosen.entry.options.len() > 1).then(|| ways(chosen, cx));
    div()
        .flex()
        .flex_col()
        .gap(px(16.))
        .child(registry::back("mcp-back").on_click(cx.listener(|shell, _, _, cx| shell.leave_entry(cx))))
        .child(heading)
        .child(div().flex().flex_wrap().gap(px(4.)).children(topics))
        .child(rows::group_with(t("drift.mcp.registry.runAs"), ways, parts))
        .child(registry::install_buttons(
            label,
            ready && !installed && !busy,
            Shell::install_mcp,
            cx,
        ))
        .into_any_element()
}

fn ways(chosen: &Chosen, cx: &mut Context<Shell>) -> AnyElement {
    let options = chosen.entry.options.iter().enumerate();
    let options = options
        .map(|(at, option)| (at.to_string().into(), way(option).into()))
        .collect();
    rows::dropdown(
        "mcp-way",
        rows::Dropdown {
            width: 260.,
            ..rows::Dropdown::one(options, chosen.at.to_string())
        },
        Rc::new(|shell, key, cx| {
            let at = key.parse().unwrap_or_default();
            shell.edit_install(|chosen| chosen.at = at, cx);
        }),
        cx,
    )
}

fn way(option: &InstallOption) -> String {
    let detail = match (option.kind, option.detail.as_str()) {
        (InstallKind::Remote, "sse") => t("drift.mcp.transport.sse"),
        (InstallKind::Remote, _) => t("drift.mcp.transport.streamable_http"),
        (_, version) => version,
    };
    format!("{} \u{b7} {detail}", kind_name(option.kind))
}

/// Where the chosen way runs it, and what that needs.
fn explained(option: &InstallOption) -> String {
    let runtime = match option.kind {
        InstallKind::Remote => return t("drift.mcp.registry.note.remote").into(),
        InstallKind::Docker => return t("drift.mcp.registry.note.docker").into(),
        InstallKind::Npm => "npx",
        InstallKind::Pypi => "uvx",
    };
    let says = match option.detail == "latest" {
        true => "drift.mcp.registry.note.latest",
        false => "drift.mcp.registry.note.local",
    };
    t_with(says, &[("runtime", runtime)])
}

fn ask(chosen: &Chosen, field: &Field, window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    let masked = field.secret && !chosen.shown.contains(&field.key);
    let look = Look {
        placeholder: field.default.clone().unwrap_or_default().into(),
        code: true,
        masked,
        live: true,
        ..Look::default()
    };
    let given = chosen.typed.get(&field.key).map_or("", String::as_str);
    let key = field.key.clone();
    let save: fields::Save = Rc::new(move |shell, text, cx| {
        shell.edit_install(|chosen| drop(chosen.typed.insert(key.clone(), text)), cx);
    });
    let id = format!("mcp-ask-{}-{}-{masked}", chosen.entry.server.name, field.key);
    let typed = fields::saved(id, (given, look), save, window, cx);
    let key = field.key.clone();
    let eye = field.secret.then(|| {
        let (icon, says) = match masked {
            true => ("icons/eye.svg", "drift.mcp.form.showValue"),
            false => ("icons/eye-off.svg", "drift.mcp.form.hideValue"),
        };
        panel::icon_button(format!("mcp-eye-{}", field.key), icon, t(says))
            .on_click(cx.listener(move |shell, _, _, cx| {
                shell.edit_install(
                    |chosen| {
                        if !chosen.shown.remove(&key) {
                            chosen.shown.insert(key.clone());
                        }
                    },
                    cx,
                );
            }))
            .into_any_element()
    });
    let needed = match field.required {
        true => "drift.mcp.registry.required",
        false => "drift.mcp.registry.optional",
    };
    let small = |text: String| {
        div()
            .text_size(text_px(11.5))
            .text_color(color::ink_faint())
            .child(text)
    };
    div()
        .flex()
        .flex_col()
        .gap(px(6.))
        .child(
            div()
                .flex()
                .items_baseline()
                .gap(px(8.))
                .text_size(text_px(12.5))
                .font_weight(FontWeight::MEDIUM)
                .child(field.label.clone())
                .child(small(t(needed).into())),
        )
        .child(fields::line([typed].into_iter().chain(eye)))
        .children(field.description.clone().map(small))
        .into_any_element()
}
