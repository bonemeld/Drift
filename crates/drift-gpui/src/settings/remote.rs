//! Remote Access: letting a phone, another computer or a browser use this computer's Drift, how each reaches it, and
//! the devices let in so far. A device asking to connect is answered in its own dialog (`linking.rs`).

use std::future::Future;
use std::rc::Rc;
use std::sync::Arc;

use drift_remote::{Phase, RemoteAccess, RemoteDevice, RemoteError, RemoteStatus};
use gpui_kit::component::input::Enter;
use gpui_kit::{
    AnyElement, ClipboardItem, Context, Div, Hsla, InteractiveElement as _, IntoElement as _, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
};

use super::fields::{self, Look};
use super::{Settings, panel, rows};
use crate::app::Shell;
use crate::design::control::{self, Tone};
use crate::design::{color, corner_px, motion, px, text_px, type_};
use crate::i18n::{t, t_with};

#[derive(Default)]
pub struct Remote {
    now: Option<RemoteStatus>,
    busy: bool,
    /// The username and password are being set.
    editing: bool,
    /// The address just copied.
    copied: Option<SharedString>,
}

impl Shell {
    /// Reads how Remote Access is doing, when its page is there to show it.
    pub fn read_remote(&mut self, cx: &mut Context<Self>) {
        if self.settings().is_none() {
            return;
        }
        let read = self.host.remote.run(|access| async move { Ok(access.status().await) });
        cx.spawn(async move |this, cx| {
            let read = read.await;
            this.update(cx, |this, cx| {
                let Some(settings) = this.settings() else { return };
                match read {
                    Ok(now) => settings.remote.now = Some(now),
                    Err(error) => settings.error = Some(error.to_string()),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn change_remote<F>(&mut self, act: impl FnOnce(Arc<RemoteAccess>) -> F + Send + 'static, cx: &mut Context<Self>)
    where
        F: Future<Output = Result<RemoteStatus, RemoteError>> + Send + 'static,
    {
        let Some(settings) = self.settings() else { return };
        if std::mem::replace(&mut settings.remote.busy, true) {
            return;
        }
        let changed = self.host.remote.run(act);
        self.ask(
            async move { Ok(changed.await) },
            |settings, changed| {
                settings.remote.busy = false;
                match changed {
                    Ok(now) => {
                        settings.remote.now = Some(now);
                        settings.remote.editing = false;
                    }
                    Err(error) => settings.error = Some(error.to_string()),
                }
            },
            cx,
        );
    }

    fn copy_address(&mut self, address: SharedString, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(address.to_string()));
        let Some(settings) = self.settings() else { return };
        settings.remote.copied = Some(address);
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(1800))
                .await;
            this.update(cx, |this, cx| {
                if let Some(settings) = this.settings() {
                    settings.remote.copied = None;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// The page as it is with a tunnel up, a password set and two devices, listening for real on nothing.
    #[cfg(feature = "snapshot")]
    pub fn stage_remote(&mut self, cx: &mut Context<Self>) {
        let device = |id: &str, name: &str, method: &str, ago: i64| RemoteDevice {
            id: id.into(),
            name: name.into(),
            token_hash: String::new(),
            method: method.into(),
            created_at: 0,
            last_seen_at: crate::clock::now_ms() - ago,
        };
        let Some(settings) = self.settings() else { return };
        settings.remote.now = Some(RemoteStatus {
            enabled: true,
            listening: true,
            lan_url: Some("https://192.168.1.20:41718".into()),
            browser: true,
            tunnel_enabled: true,
            tunnel: drift_remote::TunnelStatus {
                phase: Phase::Online,
                url: Some("https://k2v7qxmd4hzt6wnc.x3fp8rk2mq7a.opentunnel.xyz".into()),
                error: None,
            },
            devices: vec![
                device("old", "Kyle's S25 Ultra", "app", 62 * 86_400_000),
                device("phone", "Kyle's S25 Ultra", "app", 20_000),
                device("laptop", "KYLEPELHAM", "app", 4 * 86_400_000),
                device("browser", "Firefox on Windows", "password", 7_400_000),
            ],
            addresses: [
                "192.168.1.35",
                "192.168.137.1",
                "10.77.0.1",
                "172.30.112.1",
                "172.18.240.1",
            ]
            .map(|host| format!("{host}:41719"))
            .to_vec(),
            password_username: Some("kyle".into()),
            certificate_fingerprint: "4f:1c:".repeat(16).trim_end_matches(':').into(),
            error: None,
        });
        cx.notify();
    }
}

/// What the page has for another computer's Drift: that one is let in to, and does not let others in, from here.
fn away(cx: &mut Context<Shell>) -> AnyElement {
    let switch = rows::button("remote-switch", t("drift.remote.device.switch"))
        .on_click(cx.listener(|shell, _, window, cx| shell.manage_computers(window, cx)));
    let leave = rows::button("remote-sign-out", t("drift.remote.device.signOut"))
        .on_click(cx.listener(|shell, _, _, cx| shell.leave_computer(cx)));
    let line = rows::row(
        "remote-device",
        t("drift.remote.connected"),
        t("drift.remote.manageOnDesktop"),
    )
    .child(div().flex().gap(px(8.)).child(switch).child(leave));
    rows::group(t("drift.remote.title"), [line.into_any_element()])
}

pub fn render(shell: &Shell, settings: &Settings, window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    if shell.host.elsewhere() {
        return away(cx);
    }
    let page = div().flex().flex_col().gap(px(rows::APART));
    let Some(now) = &settings.remote.now else {
        return page.child(panel::plain(t("common.loading"))).into_any_element();
    };
    let page = page.child(enable(now, cx));
    if !(now.enabled && now.listening) {
        return page.into_any_element();
    }
    page.child(connect(now))
        .child(connection(&settings.remote, now, window, cx))
        .child(devices(&settings.remote, now, cx))
        .into_any_element()
}

fn small(text: impl Into<SharedString>, ink: Hsla) -> Div {
    div()
        .min_w_0()
        .text_size(text_px(12.))
        .text_color(ink)
        .child(text.into())
}

/// A line under a switch that belongs to it: what it is doing, or what it offers.
fn detail(label: Div, controls: impl IntoIterator<Item = AnyElement>) -> AnyElement {
    div()
        .flex()
        .items_center()
        .gap(px(16.))
        .min_h(px(50.))
        .px(px(rows::EDGE))
        .py(px(10.))
        .border_b_1()
        .border_color(color::edge().opacity(0.7))
        .child(label.flex_1())
        .children(controls)
        .into_any_element()
}

fn enable(now: &RemoteStatus, cx: &mut Context<Shell>) -> AnyElement {
    let on = now.enabled;
    let switch = rows::switch(
        "remote-enable",
        (
            t("drift.remote.enable").into(),
            t("drift.remote.enableDescription").into(),
        ),
        Some(on),
        Rc::new(move |shell, cx| match on {
            true => shell.change_remote(|access| async move { access.disable().await }, cx),
            false => shell.change_remote(|access| async move { access.enable().await }, cx),
        }),
        cx,
    );
    let state = match &now.error {
        Some(error) => Some(small(error.clone(), color::danger())),
        None => (on && !now.listening).then(|| small(t("drift.remote.statusStarting"), color::ink_faint())),
    };
    let state = state.map(|state| detail(state, []));
    rows::card([Some(switch), state].into_iter().flatten()).into_any_element()
}

fn connect(now: &RemoteStatus) -> AnyElement {
    let how = rows::row(
        "remote-connect",
        t("drift.remote.connect.how"),
        t("drift.remote.connect.description"),
    );
    let addresses = (!now.addresses.is_empty()).then(|| {
        let addresses = now.addresses.iter().map(|address| {
            small(address.clone(), color::ink())
                .px(px(8.))
                .py(px(3.))
                .rounded(corner_px(6.))
                .bg(color::field())
                .font_family(type_::code_font())
        });
        let label = small(t("drift.remote.connect.addresses"), color::ink_muted())
            .child(div().mt(px(8.)).flex().flex_wrap().gap(px(6.)).children(addresses));
        detail(label, [])
    });
    rows::group(
        t("drift.remote.connect.title"),
        [Some(how.into_any_element()), addresses].into_iter().flatten(),
    )
}

fn connection(remote: &Remote, now: &RemoteStatus, window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    let (tunnel, browser) = (now.tunnel_enabled, now.browser);
    let mut lines = vec![rows::switch(
        "remote-tunnel",
        (
            t("drift.remote.tunnel.title").into(),
            t("drift.remote.tunnel.description").into(),
        ),
        Some(tunnel),
        Rc::new(move |shell, cx| {
            shell.change_remote(move |access| async move { access.set_tunnel(!tunnel).await }, cx)
        }),
        cx,
    )];
    if tunnel {
        lines.push(tunnel_state(remote, now, cx));
    }
    lines.push(rows::switch(
        "remote-browser",
        (
            t("drift.remote.browser.title").into(),
            t("drift.remote.browser.description").into(),
        ),
        Some(browser),
        Rc::new(move |shell, cx| {
            shell.change_remote(move |access| async move { access.set_browser(!browser).await }, cx);
        }),
        cx,
    ));
    if browser {
        lines.extend(browser_access(remote, now, window, cx));
    }
    rows::group(t("drift.remote.connection.title"), lines)
}

fn tunnel_state(remote: &Remote, now: &RemoteStatus, cx: &mut Context<Shell>) -> AnyElement {
    let (says, ink) = match now.tunnel.phase {
        Phase::Off => ("drift.remote.tunnel.phase.off", color::ink_faint()),
        Phase::SettingUp => ("drift.remote.tunnel.phase.setting-up", color::warn()),
        Phase::Connecting => ("drift.remote.tunnel.phase.connecting", color::warn()),
        Phase::Online => ("drift.remote.tunnel.phase.online", color::ok()),
        Phase::Reconnecting => ("drift.remote.tunnel.phase.reconnecting", color::warn()),
        Phase::Failed => ("drift.remote.tunnel.phase.failed", color::danger()),
    };
    let dot = div().size(px(6.)).flex_shrink_0().rounded_full().bg(ink);
    let dot = match ink == color::warn() {
        true => motion::breathe(dot, "remote-tunnel-dot").into_any_element(),
        false => dot.into_any_element(),
    };
    let label = div()
        .flex()
        .items_center()
        .gap(px(8.))
        .min_w_0()
        .child(dot)
        .child(small(t(says), color::ink_muted()).flex_shrink_0())
        .children(now.tunnel.error.clone().map(|error| small(error, color::ink_faint())));
    let controls = match (now.tunnel.phase, &now.tunnel.url) {
        (Phase::Failed, _) => vec![
            rows::button("remote-tunnel-retry", t("drift.remote.tunnel.retry"))
                .on_click(cx.listener(|shell, _, _, cx| {
                    shell.change_remote(|access| async move { access.set_tunnel(true).await }, cx);
                }))
                .into_any_element(),
        ],
        // With browser access on, the address is among those it lists.
        (_, Some(url)) if !now.browser => address("remote-tunnel-url", url, remote, cx),
        _ => Vec::new(),
    };
    detail(label, controls)
}

/// An address to open on the other device, with a button that copies it.
fn address(id: &'static str, url: &str, remote: &Remote, cx: &mut Context<Shell>) -> Vec<AnyElement> {
    let url = SharedString::from(url.to_string());
    let label = match remote.copied.as_ref() == Some(&url) {
        true => t("drift.remote.copied"),
        false => t("drift.remote.copy"),
    };
    let shown = small(url.clone(), color::ink())
        .truncate()
        .font_family(type_::code_font());
    let copy =
        rows::button(id, label).on_click(cx.listener(move |shell, _, _, cx| shell.copy_address(url.clone(), cx)));
    vec![shown.into_any_element(), copy.into_any_element()]
}

fn browser_access(
    remote: &Remote,
    now: &RemoteStatus,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> Vec<AnyElement> {
    let lan = match &now.lan_url {
        Some(url) => address("remote-lan-url", url, remote, cx),
        None => vec![small(t("drift.remote.noLanAddress"), color::ink_faint()).into_any_element()],
    };
    let mut lines = vec![detail(small(t("drift.remote.browser.lan"), color::ink_muted()), lan)];
    if let Some(url) = now.tunnel.url.as_ref().filter(|_| now.tunnel_enabled) {
        lines.push(detail(
            small(t("drift.remote.browser.anywhere"), color::ink_muted()),
            address("remote-anywhere-url", url, remote, cx),
        ));
    }
    lines.push(password(now.password_username.as_deref(), cx));
    if remote.editing {
        lines.push(password_form(
            now.password_username.clone().unwrap_or_default(),
            window,
            cx,
        ));
    }
    let print = small(now.certificate_fingerprint.clone(), color::ink_faint())
        .max_w(px(400.))
        .font_family(type_::code_font());
    let title = small(t("drift.remote.certificate.title"), color::ink_muted())
        .child(small(t("drift.remote.certificate.description"), color::ink_faint()).mt(px(2.)));
    lines.push(detail(title, [print.into_any_element()]));
    lines
}

fn password(username: Option<&str>, cx: &mut Context<Shell>) -> AnyElement {
    let label = match username {
        Some(username) => small(
            t_with("drift.remote.password.signedInAs", &[("username", username)]),
            color::ink_muted(),
        ),
        None => small(t("drift.remote.password.unset"), color::warn()),
    };
    let edit = cx.listener(|shell: &mut Shell, _: &gpui_kit::ClickEvent, _, cx| {
        if let Some(settings) = shell.settings() {
            settings.remote.editing = true;
            cx.notify();
        }
    });
    let mut controls = Vec::new();
    match username {
        None => controls.push(
            control::button("remote-password-edit", t("drift.remote.password.setUp"), Tone::Primary)
                .on_click(edit)
                .into_any_element(),
        ),
        Some(_) => {
            controls.push(
                rows::button("remote-password-edit", t("drift.remote.password.change"))
                    .on_click(edit)
                    .into_any_element(),
            );
            controls.push(
                rows::button("remote-password-off", t("drift.remote.password.turnOff"))
                    .on_click(cx.listener(|shell, _, _, cx| {
                        shell.change_remote(|access| async move { access.set_password(None).await }, cx);
                    }))
                    .into_any_element(),
            );
        }
    }
    detail(label, controls)
}

fn password_form(username: String, window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    let look = |masked, start: String| Look {
        width: Some(208.),
        masked,
        start: start.into(),
        ..Look::default()
    };
    let boxes = [
        ("drift.remote.password.username", look(false, username)),
        ("drift.remote.password.password", look(true, String::new())),
        ("drift.remote.password.confirm", look(true, String::new())),
    ]
    .map(|(label, look)| (label, fields::draft(label, &look, window, cx), look));
    let lines = boxes.each_ref().map(|(label, input, look)| {
        div()
            .flex()
            .items_center()
            .justify_between()
            .child(small(t(label), color::ink_muted()))
            .child(fields::boxed(input, look))
    });
    let typed = boxes.map(|(_, input, _)| input);
    let submit = Rc::new(move |shell: &mut Shell, cx: &mut Context<Shell>| {
        let username = fields::text(&typed[0], cx);
        // Spaces around a password are part of it.
        let [password, again] = [&typed[1], &typed[2]].map(|input| input.read(cx).value().to_string());
        if password != again {
            return shell.settings_error(t("drift.remote.password.mismatch"), cx);
        }
        shell.change_remote(
            move |access| async move { access.set_password(Some((username, password))).await },
            cx,
        );
    });
    let entered = submit.clone();
    let buttons = div()
        .flex()
        .justify_end()
        .gap(px(8.))
        .child(
            rows::button("remote-password-cancel", t("drift.remote.password.cancel")).on_click(cx.listener(
                |shell, _, _, cx| {
                    if let Some(settings) = shell.settings() {
                        settings.remote.editing = false;
                        cx.notify();
                    }
                },
            )),
        )
        .child(
            control::button("remote-password-save", t("drift.remote.password.save"), Tone::Primary)
                .on_click(cx.listener(move |shell, _, _, cx| submit(shell, cx))),
        );
    div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .px(px(rows::EDGE))
        .py(px(14.))
        .border_b_1()
        .border_color(color::edge().opacity(0.7))
        .capture_action(cx.listener(move |shell, _: &Enter, _, cx| entered(shell, cx)))
        .children(lines)
        .child(small(t("drift.remote.password.note"), color::ink_faint()))
        .child(buttons)
        .into_any_element()
}

fn devices(remote: &Remote, now: &RemoteStatus, cx: &mut Context<Shell>) -> AnyElement {
    let sign_out = |id: Option<String>, cx: &mut Context<Shell>| {
        let (key, label) = match &id {
            Some(id) => (format!("remote-device-{id}"), t("drift.remote.devices.revoke")),
            None => ("remote-devices-all".into(), t("drift.remote.devices.revokeAll")),
        };
        let button = rows::button(key, label);
        match remote.busy {
            true => control::disabled(button),
            false => button.on_click(cx.listener(move |shell, _, _, cx| {
                let id = id.clone();
                shell.change_remote(move |access| async move { access.revoke(id.as_deref()).await }, cx);
            })),
        }
        .into_any_element()
    };
    let all = (now.devices.len() > 1).then(|| sign_out(None, cx));
    let mut latest: Vec<_> = now.devices.iter().collect();
    latest.sort_by_key(|device| std::cmp::Reverse(device.last_seen_at));
    let mut lines: Vec<_> = latest
        .into_iter()
        .map(|device| {
            rows::row(format!("remote-{}", device.id), device.name.clone(), about(device))
                .child(sign_out(Some(device.id.clone()), cx))
                .into_any_element()
        })
        .collect();
    if lines.is_empty() {
        lines.push(panel::plain(t("drift.remote.devices.empty")));
    }
    rows::group_with(t("drift.remote.devices.title"), all, lines)
}

/// How a device signed in and when it was last here.
fn about(device: &RemoteDevice) -> String {
    let method = match device.method.as_str() {
        "app" => t("drift.remote.devices.app"),
        "password" => t("drift.remote.devices.password"),
        _ => t("drift.remote.devices.link"),
    };
    let seen = crate::clock::ago(device.last_seen_at, crate::clock::now_ms());
    format!(
        "{method} · {}",
        t_with("drift.remote.devices.lastSeen", &[("time", &seen)])
    )
}
