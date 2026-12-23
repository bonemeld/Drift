//! MCP servers: each with its state, sign-in and switches, and the page one is added or changed on.

mod editor;
mod form;

use std::future::Future;

use drift_engine::config::bundles::Bundle;
use drift_engine::mcp::{Era, ServerStatus, State, Transport};
use gpui_kit::{
    AnyElement, Context, Hsla, IntoElement as _, ParentElement as _, StatefulInteractiveElement as _, Styled as _,
    Window, div,
};

use super::panel::{self, Item};
use super::{Settings, plugins, rows};
use crate::app::Shell;
use crate::design::control::{self, Tone};
use crate::design::{color, px};
use crate::engine::Error;
use crate::i18n::{t, t_with};
use form::Form;

#[derive(Default)]
pub struct Mcp {
    servers: Vec<ServerStatus>,
    /// The server being added or changed, in place of the list.
    pub form: Option<Form>,
    /// The server something is being done to.
    busy: Option<String>,
    /// The server whose removal was asked for once.
    removing: Option<String>,
}

impl Mcp {
    pub fn server(&self, name: &str) -> Option<&ServerStatus> {
        self.servers.iter().find(|server| server.server.name == name)
    }
}

/// What a finished action leaves to do: say something, or open a sign-in page.
#[derive(Default)]
struct Done {
    notice: Option<String>,
    page: Option<String>,
}

/// Whether turns in `workspace` are offered the server: that workspace's own choice, else the server's switch.
fn on_in(server: &ServerStatus, workspace: &str) -> bool {
    let choices = &server.server.workspaces;
    choices
        .iter()
        .find(|choice| choice.workspace_id == workspace)
        .map_or(server.server.enabled, |choice| choice.enabled)
}

/// What the plug button would do; none for a server that is off, connecting or unreadable.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Plug {
    Connect,
    Disconnect,
}

fn plug(server: &ServerStatus, workspace: Option<&str>) -> Option<Plug> {
    match server.state {
        _ if server.unreadable => None,
        _ if workspace.is_some_and(|id| !on_in(server, id)) => Some(Plug::Connect),
        State::Connected => Some(Plug::Disconnect),
        State::Disconnected | State::Failed => Some(Plug::Connect),
        State::Connecting | State::Disabled => None,
    }
}

impl Shell {
    pub fn read_mcp(&mut self, cx: &mut Context<Self>) {
        let client = self.client.clone();
        self.ask(
            async move { client.mcp_servers().await },
            |settings, servers| settings.mcp.servers = servers,
            cx,
        );
    }

    /// A server changed, or with none, the one named went, while settings are open.
    pub fn mcp_changed(&mut self, name: &str, server: Option<&ServerStatus>) {
        let Some(settings) = self.settings() else { return };
        let servers = &mut settings.mcp.servers;
        let at = servers.iter().position(|held| held.server.name == name);
        match (at, server) {
            (Some(at), Some(server)) => servers[at] = server.clone(),
            (Some(at), None) => {
                servers.remove(at);
            }
            (None, Some(server)) => servers.push(server.clone()),
            (None, None) => {}
        }
    }

    /// Does one thing to a server; the events that follow bring its new state.
    fn act_on_mcp(
        &mut self,
        name: &str,
        act: impl Future<Output = Result<Done, Error>> + 'static,
        cx: &mut Context<Self>,
    ) {
        let Some(settings) = self.settings() else { return };
        settings.mcp.busy = Some(name.to_string());
        settings.mcp.removing = None;
        settings.error = None;
        settings.notice = None;
        cx.spawn(async move |this, cx| {
            let done = act.await;
            this.update(cx, |this, cx| {
                let Some(settings) = this.settings() else { return };
                settings.mcp.busy = None;
                match done {
                    Ok(done) => {
                        settings.notice = done.notice;
                        if let Some(page) = done.page {
                            cx.open_url(&page);
                        }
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

    fn close_mcp_editor(&mut self, cx: &mut Context<Self>) {
        if let Some(settings) = self.settings() {
            settings.mcp.form = None;
        }
        cx.notify();
    }

    /// Saves the form. A new name is given first, so the save that follows keeps the secrets saved under it.
    fn save_mcp(&mut self, cx: &mut Context<Self>) {
        let (client, workspace) = (self.client.clone(), self.selected_workspace.clone());
        let Some(settings) = self.settings() else { return };
        let Some(form) = &mut settings.mcp.form else { return };
        let (name, config) = match form.config() {
            Ok(made) => made,
            Err(problem) => {
                form.error = Some(t(problem).into());
                return cx.notify();
            }
        };
        form.error = None;
        settings.mcp.busy = Some(name.clone());
        let (original, trusted) = (form.original.clone(), form.trusted);
        let save = async move {
            let workspace = workspace.as_deref();
            let mut held = original.clone();
            if let Some(before) = original.filter(|before| *before != name) {
                if let Err(error) = client.rename_mcp(&before, &name, workspace).await {
                    return Ok((held, Err(error)));
                }
                held = Some(name.clone());
            }
            let saved = client
                .save_mcp(&name, &config, (held.is_none(), trusted, workspace))
                .await;
            Ok((held, saved))
        };
        self.ask(
            save,
            |settings, (held, saved)| {
                settings.mcp.busy = None;
                match (saved, &mut settings.mcp.form) {
                    (Ok(_), form) => *form = None,
                    (Err(error), Some(form)) => {
                        form.original = held;
                        form.error = Some(error.to_string());
                    }
                    (Err(_), None) => {}
                }
            },
            cx,
        );
    }

    fn remove_mcp(&mut self, name: String, cx: &mut Context<Self>) {
        let Some(settings) = self.settings() else { return };
        if settings.mcp.removing.as_ref() != Some(&name) {
            settings.mcp.removing = Some(name);
            return cx.notify();
        }
        let client = self.client.clone();
        self.act_on_mcp(
            &name.clone(),
            async move {
                client.remove_mcp(&name).await?;
                Ok(Done {
                    notice: Some(t_with("drift.mcp.removed", &[("name", &name)])),
                    page: None,
                })
            },
            cx,
        );
    }

    fn plug_mcp(&mut self, name: String, plug: Plug, cx: &mut Context<Self>) {
        let (client, workspace) = (self.client.clone(), self.selected_workspace.clone());
        self.act_on_mcp(
            &name.clone(),
            async move {
                client
                    .connect_mcp(&name, plug == Plug::Connect, workspace.as_deref())
                    .await?;
                Ok(Done::default())
            },
            cx,
        );
    }

    fn enable_mcp(&mut self, name: String, enabled: bool, cx: &mut Context<Self>) {
        let (client, workspace) = (self.client.clone(), self.selected_workspace.clone());
        self.act_on_mcp(
            &name.clone(),
            async move {
                client.enable_mcp(&name, enabled, workspace.as_deref()).await?;
                Ok(Done::default())
            },
            cx,
        );
    }

    pub fn sign_in_mcp(&mut self, name: String, cx: &mut Context<Self>) {
        let client = self.client.clone();
        self.act_on_mcp(
            &name.clone(),
            async move {
                let page = client.sign_in_mcp(&name).await?;
                Ok(Done {
                    notice: Some(t_with("drift.mcp.signInOpened", &[("name", &name)])),
                    page: Some(page.url),
                })
            },
            cx,
        );
    }

    fn sign_out_mcp(&mut self, name: String, cx: &mut Context<Self>) {
        let client = self.client.clone();
        self.act_on_mcp(
            &name.clone(),
            async move {
                client.sign_out_mcp(&name).await?;
                Ok(Done::default())
            },
            cx,
        );
    }
}

pub fn render(shell: &Shell, settings: &Settings, window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    let mcp = &settings.mcp;
    if let Some(form) = &mcp.form {
        return editor::render(form, mcp.busy.is_some(), window, cx);
    }
    let add = rows::button("mcp-add", t("drift.mcp.add")).on_click(cx.listener(|shell, _, _, cx| {
        if let Some(settings) = shell.settings() {
            settings.mcp.form = Some(Form::new());
        }
        cx.notify();
    }));
    let mut servers: Vec<&ServerStatus> = mcp.servers.iter().collect();
    servers.sort_by_key(|server| server.server.name.to_lowercase());
    // A bundle's servers are switched with the bundle.
    let (bundled, own): (Vec<_>, Vec<_>) = servers.into_iter().partition(|server| server.server.bundle.is_some());
    let workspace = shell.selected_workspace.as_deref();
    let mut lines: Vec<AnyElement> = own
        .into_iter()
        .map(|server| server_row(server, mcp, workspace, cx))
        .collect();
    lines.extend(bundle_rows(shell, &settings.plugins.bundles, &bundled, cx));
    if lines.is_empty() {
        lines.push(panel::plain(t("dialog.mcp.empty")));
    }
    lines.push(panel::plain(t("drift.mcp.engineDescription")));
    rows::group_with(t("drift.mcp.servers"), Some(add.into_any_element()), lines)
}

/// The bundles that brought servers, each switched on its own page.
fn bundle_rows(
    shell: &Shell,
    bundles: &[Bundle],
    servers: &[&ServerStatus],
    cx: &mut Context<Shell>,
) -> Vec<AnyElement> {
    let brought = |bundle: &Bundle| {
        let servers = servers.iter();
        servers
            .filter(|server| server.server.bundle.as_ref() == Some(&bundle.id))
            .count()
    };
    bundles
        .iter()
        .map(|bundle| (bundle, brought(bundle)))
        .filter(|(_, count)| *count > 0)
        .map(|(bundle, count)| {
            let about = t_with("drift.bundles.fromBundle", &[("count", &count.to_string())]);
            plugins::elsewhere(shell, bundle, about, cx)
        })
        .collect()
}

/// The server's state in words, and the colour they are said in.
pub fn status(server: &ServerStatus, busy: bool, workspace: Option<&str>) -> (String, Hsla) {
    let off_here = server.state != State::Disabled && workspace.is_some_and(|id| !on_in(server, id));
    let (key, ink) = match server.state {
        _ if busy => ("common.loading", color::ink_faint()),
        _ if off_here => ("drift.mcp.status.offHere", color::ink_faint()),
        State::Connected => ("mcp.status.connected", color::ok()),
        State::Connecting => ("drift.mcp.status.connecting", color::ink_faint()),
        State::Disconnected => ("drift.mcp.status.disconnected", color::ink_faint()),
        State::Disabled => ("mcp.status.disabled", color::ink_faint()),
        State::Failed if server.needs_sign_in => ("drift.mcp.status.needsSignIn", color::warn()),
        State::Failed => match &server.error {
            Some(error) => return (error.clone(), color::danger()),
            None => ("mcp.status.failed", color::danger()),
        },
    };
    (t(key).into(), ink)
}

/// Where a server that is off is on, as seen from `workspace`.
fn scope(server: &ServerStatus, workspace: Option<&str>) -> Option<&'static str> {
    let workspace = workspace.filter(|_| !server.server.enabled)?;
    match on_in(server, workspace) {
        true => Some(t("drift.mcp.scope.chosen")),
        false => {
            let elsewhere = server.server.workspaces.iter().any(|choice| choice.enabled);
            elsewhere.then(|| t("drift.mcp.scope.elsewhere"))
        }
    }
}

/// How the engine talks to it: its transport, and once connected the version it agreed to.
fn protocol(server: &ServerStatus) -> String {
    let transport = match server.transport {
        Transport::Stdio => "drift.mcp.transport.stdio",
        Transport::StreamableHttp => "drift.mcp.transport.streamable_http",
        Transport::Sse => "drift.mcp.transport.sse",
    };
    let era = server.era.map(|era| match era {
        Era::Stateless => t("drift.mcp.era.stateless").to_string(),
        Era::Legacy => t("drift.mcp.era.legacy").to_string(),
    });
    [Some(t(transport).to_string()), server.protocol.clone(), era]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" \u{b7} ")
}

fn server_row(server: &ServerStatus, mcp: &Mcp, workspace: Option<&str>, cx: &mut Context<Shell>) -> AnyElement {
    let name = &server.server.name;
    let (says, ink) = status(server, mcp.busy.as_ref() == Some(name), workspace);
    let about = div()
        .flex()
        .flex_wrap()
        .gap_x(px(8.))
        .child(div().min_w_0().text_color(ink).child(says))
        .children(scope(server, workspace).map(|scope| div().text_color(color::ink_muted()).child(scope)))
        .child(protocol(server));
    panel::item(Item {
        id: format!("mcp-{name}").into(),
        logo: None,
        title: name.clone().into(),
        badges: Vec::new(),
        lines: vec![about.into_any_element()],
        actions: actions(server, mcp, workspace, cx),
    })
    .into_any_element()
}

/// Remove, sign in or out, edit, turn on or off here, and the switch for every workspace.
fn actions(server: &ServerStatus, mcp: &Mcp, workspace: Option<&str>, cx: &mut Context<Shell>) -> Vec<AnyElement> {
    let name = server.server.name.clone();
    let locked = mcp.busy.is_some();
    let act = |button: gpui_kit::Stateful<gpui_kit::Div>,
               usable: bool,
               act: fn(&mut Shell, String, &mut Context<Shell>),
               cx: &mut Context<Shell>| {
        let name = name.clone();
        match usable && !locked {
            true => button.on_click(cx.listener(move |shell, _, _, cx| act(shell, name.clone(), cx))),
            false => control::disabled(button),
        }
        .into_any_element()
    };
    let remove = match mcp.removing.as_ref() == Some(&name) {
        true => control::button(format!("mcp-remove-{name}"), t("drift.mcp.confirmRemove"), Tone::Danger),
        false => panel::icon_button(format!("mcp-remove-{name}"), "icons/trash.svg", t("drift.mcp.remove")),
    };
    let mut actions = vec![act(remove, true, Shell::remove_mcp, cx)];
    if server.needs_sign_in {
        let button = rows::button(format!("mcp-sign-in-{name}"), t("drift.mcp.signIn"));
        actions.push(act(button, true, Shell::sign_in_mcp, cx));
    }
    if server.signed_in {
        let button = rows::button(format!("mcp-sign-out-{name}"), t("drift.mcp.signOut"));
        actions.push(act(button, true, Shell::sign_out_mcp, cx));
    }
    let edit = panel::icon_button(format!("mcp-edit-{name}"), "icons/square-pen.svg", t("common.edit"));
    actions.push(act(edit, true, Shell::edit_mcp_server, cx));
    let plug = plug(server, workspace);
    let (icon, says) = match (plug, workspace) {
        (Some(Plug::Disconnect), Some(_)) => ("icons/unplug.svg", "drift.mcp.offHere"),
        (Some(Plug::Disconnect), None) => ("icons/unplug.svg", "common.disconnect"),
        (_, Some(_)) => ("icons/plug.svg", "drift.mcp.onHere"),
        (_, None) => ("icons/plug.svg", "common.connect"),
    };
    let button = panel::icon_button(format!("mcp-plug-{name}"), icon, t(says));
    let change: fn(&mut Shell, String, &mut Context<Shell>) = match plug {
        Some(Plug::Disconnect) => |shell, name, cx| shell.plug_mcp(name, Plug::Disconnect, cx),
        _ => |shell, name, cx| shell.plug_mcp(name, Plug::Connect, cx),
    };
    actions.push(act(button, plug.is_some(), change, cx));
    let enabled = server.server.enabled;
    let toggle = control::hinted(
        control::toggle(format!("mcp-switch-{name}"), enabled),
        t("drift.mcp.switchHint"),
    );
    let flip: fn(&mut Shell, String, &mut Context<Shell>) = match enabled {
        true => |shell, name, cx| shell.enable_mcp(name, false, cx),
        false => |shell, name, cx| shell.enable_mcp(name, true, cx),
    };
    actions.push(act(toggle, !server.unreadable, flip, cx));
    actions
}

impl Shell {
    fn edit_mcp_server(&mut self, name: String, cx: &mut Context<Self>) {
        if let Some(settings) = self.settings() {
            let servers = &settings.mcp.servers;
            let server = servers.iter().find(|server| server.server.name == name);
            settings.mcp.form = server.map(|server| Form::of(&server.server));
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn server(state: &str, enabled: bool, chosen: Option<bool>) -> ServerStatus {
        let workspaces: Vec<_> = chosen
            .map(|enabled| json!({ "workspaceId": "here", "enabled": enabled }))
            .into_iter()
            .collect();
        serde_json::from_value(json!({
            "name": "files",
            "config": { "type": "stdio", "command": "npx", "args": [], "env": [] },
            "enabled": enabled, "readOnlyTrusted": true, "updatedAt": 0, "workspaces": workspaces,
            "state": state, "tools": [], "transport": "stdio",
            "needsSignIn": false, "signedIn": false, "unreadable": false,
        }))
        .unwrap()
    }

    #[test]
    fn a_workspaces_choice_beats_the_switch() {
        let chosen = server("connected", false, Some(true));
        assert!(on_in(&chosen, "here") && !on_in(&chosen, "elsewhere"));
        assert_eq!(scope(&chosen, Some("here")), Some(t("drift.mcp.scope.chosen")));
        assert_eq!(scope(&chosen, Some("elsewhere")), Some(t("drift.mcp.scope.elsewhere")));
        assert_eq!(scope(&chosen, None), None);
    }

    #[test]
    fn the_plug_connects_what_is_off_here_and_disconnects_what_is_connected() {
        assert_eq!(
            plug(&server("connected", true, None), Some("here")),
            Some(Plug::Disconnect)
        );
        assert_eq!(
            plug(&server("connected", true, Some(false)), Some("here")),
            Some(Plug::Connect)
        );
        assert_eq!(plug(&server("connecting", true, None), Some("here")), None);
        assert_eq!(plug(&server("disabled", false, None), None), None);
    }
}
