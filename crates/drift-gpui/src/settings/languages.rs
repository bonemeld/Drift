//! Language servers: every one Drift could use, whether it is installed and answers, and how to get one that is
//! missing.

use std::collections::HashMap;
use std::future::Future;

use drift_types::api::{LspEnabled, LspServer};
use drift_types::lsp::{LspSource, LspState, LspStatus};
use gpui_kit::{
    AnyElement, Context, Hsla, IntoElement as _, ParentElement as _, StatefulInteractiveElement as _, Styled as _, div,
};

use super::panel::{self, Item};
use super::rows;
use crate::app::Shell;
use crate::design::{Cut as _, color, control, px, text_px, type_};
use crate::engine::{Client, Error};
use crate::i18n::{t, t_with};

#[derive(Default)]
pub struct Languages {
    servers: Vec<LspStatus>,
    /// The server being installed, checked or switched.
    busy: Option<String>,
    /// Why each server's last action failed, by its name.
    failures: HashMap<String, String>,
}

impl Shell {
    pub fn read_language_servers(&mut self, cx: &mut Context<Self>) {
        let (client, workspace) = (self.client.clone(), self.selected_workspace.clone());
        self.ask(
            async move { client.language_servers(workspace.as_deref()).await },
            |settings, servers| settings.languages.servers = servers,
            cx,
        );
    }

    /// Does one thing to a server, keeping a failure beside it, and says `done` when it worked.
    fn act_on_server<F>(
        &mut self,
        server: LspServer,
        act: impl FnOnce(Client, LspServer) -> F,
        done: Option<String>,
        cx: &mut Context<Self>,
    ) where
        F: Future<Output = Result<Vec<LspStatus>, Error>> + 'static,
    {
        let Some(settings) = self.settings() else { return };
        settings.languages.busy = Some(server.name.clone());
        settings.languages.failures.remove(&server.name);
        let name = server.name.clone();
        let acted = act(self.client.clone(), server);
        self.ask(
            async move { Ok(acted.await) },
            move |settings, answer| {
                settings.languages.busy = None;
                match answer {
                    Ok(servers) => {
                        settings.languages.servers = servers;
                        settings.notice = done;
                    }
                    Err(error) => {
                        settings.languages.failures.insert(name, error.to_string());
                    }
                }
            },
            cx,
        );
    }

    fn named_server(&self, name: &str) -> LspServer {
        LspServer {
            name: name.to_string(),
            workspace: self.selected_workspace.clone(),
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Group {
    Installed,
    Missing,
    Off,
}

const GROUPS: [(Group, &str); 3] = [
    (Group::Installed, "drift.lsp.group.installed"),
    (Group::Missing, "drift.lsp.group.missing"),
    (Group::Off, "drift.lsp.group.off"),
];

fn group_of(state: LspState) -> Group {
    match state {
        LspState::Off => Group::Off,
        LspState::Missing => Group::Missing,
        LspState::Found | LspState::Running | LspState::Works | LspState::Failed => Group::Installed,
    }
}

pub fn render(languages: &Languages, cx: &mut Context<Shell>) -> AnyElement {
    let mut groups = Vec::new();
    for (group, title) in GROUPS {
        let servers: Vec<AnyElement> = languages
            .servers
            .iter()
            .filter(|server| group_of(server.state) == group)
            .map(|server| server_row(server, languages, cx))
            .collect();
        if servers.is_empty() {
            continue;
        }
        let refresh = groups.is_empty().then(|| {
            rows::button("lsp-refresh", t("drift.lsp.refresh"))
                .on_click(cx.listener(|shell, _, _, cx| shell.read_language_servers(cx)))
                .into_any_element()
        });
        groups.push(rows::group_with(t(title), refresh, servers));
    }
    div()
        .flex()
        .flex_col()
        .gap(px(rows::APART))
        .children(groups)
        .into_any_element()
}

fn state(state: LspState) -> (&'static str, Hsla) {
    match state {
        LspState::Off => ("drift.lsp.state.off", color::ink_faint()),
        LspState::Missing => ("drift.lsp.state.missing", color::ink_faint()),
        LspState::Found => ("drift.lsp.state.found", color::ink_muted()),
        LspState::Running => ("drift.lsp.state.running", color::ok()),
        LspState::Works => ("drift.lsp.state.works", color::ok()),
        LspState::Failed => ("drift.lsp.state.failed", color::danger()),
    }
}

fn server_row(server: &LspStatus, languages: &Languages, cx: &mut Context<Shell>) -> AnyElement {
    let source = match server.source {
        LspSource::Builtin => None,
        LspSource::Plugin => Some(t_with(
            "drift.lsp.source.plugin",
            &[("plugin", server.plugin.as_deref().unwrap_or_default())],
        )),
        LspSource::Config => Some(t("drift.lsp.source.config").to_string()),
    };
    // Its heading already says of a server that it is missing or off.
    let says = (group_of(server.state) == Group::Installed).then(|| {
        let (says, ink) = state(server.state);
        div().flex_shrink_0().text_color(ink).child(t(says))
    });
    let about = div()
        .flex()
        .gap(px(8.))
        .min_w_0()
        .children(says)
        .child(div().min_w_0().truncate().cut(server.extensions.join("  ")))
        .into_any_element();
    let command = div()
        .min_w_0()
        .truncate()
        .font_family(type_::code_font())
        .text_size(text_px(12.))
        .text_color(color::ink_faint())
        .cut(server.command.clone())
        .into_any_element();
    let failure = languages
        .failures
        .get(&server.name)
        .or(server.error.as_ref())
        .map(|why| div().text_color(color::danger()).child(why.clone()).into_any_element());
    let row = panel::item(Item {
        id: format!("lsp-{}", server.name).into(),
        logo: None,
        title: server.label.clone().into(),
        badges: [command]
            .into_iter()
            .chain(source.map(|source| rows::badge(source, color::ink_muted(), false)))
            .collect(),
        lines: [about].into_iter().chain(failure).collect(),
        actions: actions(server, languages.busy.as_deref(), cx),
    });
    control::hinted(row, t_with("drift.lsp.benefit", &[("language", &server.label)])).into_any_element()
}

/// Installing or reading up on a missing server, checking an installed one, and turning it on and off.
fn actions(server: &LspStatus, busy: Option<&str>, cx: &mut Context<Shell>) -> Vec<AnyElement> {
    let mut actions = match server.state {
        LspState::Missing => missing(server, busy, cx),
        LspState::Off => Vec::new(),
        _ => {
            let label = match busy == Some(server.name.as_str()) {
                true => t("drift.lsp.checking"),
                false => t("drift.lsp.check"),
            };
            let name = server.name.clone();
            let button = control::hinted(
                rows::button(format!("lsp-check-{name}"), label),
                t("drift.lsp.checkTitle"),
            );
            let button = match busy {
                Some(_) => control::disabled(button),
                None => button.on_click(cx.listener(move |shell, _, _, cx| {
                    let server = shell.named_server(&name);
                    let check = |client: Client, server| async move { client.check_language_server(&server).await };
                    shell.act_on_server(server, check, None, cx);
                })),
            };
            vec![button.into_any_element()]
        }
    };
    // There is nothing to turn off until it is installed.
    if server.source != LspSource::Config && server.state != LspState::Missing {
        let (name, enabled) = (server.name.clone(), server.state == LspState::Off);
        let toggle = control::toggle(format!("lsp-toggle-{name}"), !enabled);
        let toggle = match busy {
            Some(_) => control::disabled(toggle),
            None => toggle.on_click(cx.listener(move |shell, _, _, cx| {
                let server = shell.named_server(&name);
                let switch = move |client: Client, server: LspServer| async move {
                    let LspServer { name, workspace } = server;
                    let change = LspEnabled {
                        name,
                        enabled,
                        workspace,
                    };
                    client.enable_language_server(&change).await
                };
                shell.act_on_server(server, switch, None, cx);
            })),
        };
        actions.push(toggle.into_any_element());
    }
    actions
}

/// What can be done about a server that is not installed: the install Drift can run, what it needs, or its guide.
fn missing(server: &LspStatus, busy: Option<&str>, cx: &mut Context<Shell>) -> Vec<AnyElement> {
    let said = |text: String| {
        div()
            .flex_shrink_0()
            .text_size(text_px(12.))
            .text_color(color::ink_faint())
            .child(text)
    };
    let install = server.install.as_ref().map(|command| {
        let label = match busy == Some(server.name.as_str()) {
            true => t("drift.lsp.installing"),
            false => t("drift.lsp.install"),
        };
        let (name, language) = (server.name.clone(), server.label.clone());
        let button = control::hinted(
            rows::button(format!("lsp-install-{name}"), label),
            t_with("drift.lsp.installTitle", &[("command", command)]),
        );
        match busy {
            Some(_) => control::disabled(button),
            None => button.on_click(cx.listener(move |shell, _, _, cx| {
                let server = shell.named_server(&name);
                let done = t_with("drift.lsp.installed", &[("name", &language)]);
                let install = |client: Client, server| async move { client.install_language_server(&server).await };
                shell.act_on_server(server, install, Some(done), cx);
            })),
        }
        .into_any_element()
    });
    let needs = (!server.needs.is_empty()).then(|| {
        let programs = server.needs.join(" / ");
        said(t_with("drift.lsp.needs", &[("programs", &programs)])).into_any_element()
    });
    let note = server
        .note
        .clone()
        .map(|note| said(note).max_w(px(224.)).truncate().into_any_element());
    let guide = server.guide.clone().map(|guide| {
        let button = control::quiet(format!("lsp-guide-{}", server.name), t("drift.lsp.guide"));
        control::hinted(button, guide.clone())
            .on_click(move |_, _, cx| cx.open_url(&guide))
            .into_any_element()
    });
    [needs, note, guide, install].into_iter().flatten().collect()
}
