//! A provider's connect panel: its sign-in methods as tabs, an API key box, a browser sign-in with a pasted code or
//! one the engine catches itself, its accounts once it has sign-ins, and Disconnect.

use drift_engine::api::providers::{OAuthMode, OAuthStarted, ProviderStatus};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::{
    AnyElement, AppContext as _, ClipboardItem, Context, Div, ElementId, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, Stateful, StatefulInteractiveElement as _, Styled as _, Window, div,
};

use super::providers::Tone;
use crate::app::Shell;
use crate::design::{color, control, corner_px, px, text_px};
use crate::engine::Error;
use crate::i18n::{t, t_with};

/// A way to connect: a browser sign-in in `mode`, named `label`, or an API key when `mode` is none.
struct Method {
    mode: Option<OAuthMode>,
    label: &'static str,
}

/// Sign-in methods per provider, in the order the panel lists them; every other provider takes an API key.
fn methods(provider: &str) -> Vec<Method> {
    let oauth = |mode, label| Method {
        mode: Some(mode),
        label,
    };
    let key = Method { mode: None, label: "" };
    match provider {
        "anthropic" => vec![
            oauth(OAuthMode::Max, "Claude Pro/Max"),
            oauth(OAuthMode::Console, "Anthropic Console"),
            key,
        ],
        "openai" => vec![oauth(OAuthMode::Chatgpt, "ChatGPT (Plus, Pro, Team)"), key],
        "xai" => vec![oauth(OAuthMode::Supergrok, "SuperGrok"), key],
        "google" => vec![oauth(OAuthMode::Antigravity, "Google AI Pro/Ultra (Antigravity)"), key],
        _ => vec![key],
    }
}

/// Whether connecting worked, and the providers as the engine reads them after.
type Outcome = (Result<(), Error>, Result<Vec<ProviderStatus>, Error>);

#[derive(Clone, Copy, PartialEq)]
enum Pending {
    Connect,
    Disconnect,
}

pub struct Connect {
    method: usize,
    key: Entity<InputState>,
    code: Entity<InputState>,
    pending: Option<Pending>,
    error: Option<String>,
    started: Option<OAuthStarted>,
    copied: bool,
    pub accounts: super::accounts::Accounts,
}

impl Connect {
    pub fn new(window: &mut Window, cx: &mut Context<Shell>) -> Self {
        let key = cx.new(|cx| {
            InputState::new(window, cx)
                .masked(true)
                .placeholder(t("provider.connect.apiKey.placeholder"))
        });
        let code = cx.new(|cx| InputState::new(window, cx).placeholder(t("provider.connect.oauth.code.placeholder")));
        for input in [&key, &code] {
            cx.subscribe_in(input, window, |shell, _, event: &InputEvent, window, cx| match event {
                InputEvent::Change => cx.notify(),
                InputEvent::PressEnter { .. } => shell.submit_connect(window, cx),
                _ => {}
            })
            .detach();
        }
        Self {
            method: 0,
            key,
            code,
            pending: None,
            error: None,
            started: None,
            copied: false,
            accounts: super::accounts::Accounts::new(window, cx),
        }
    }

    /// Back to the first method with nothing typed, for another provider.
    pub fn reset(&mut self, window: &mut Window, cx: &mut Context<Shell>) {
        self.method = 0;
        self.pending = None;
        self.error = None;
        self.started = None;
        for input in [&self.key, &self.code] {
            input.update(cx, |input, cx| input.set_value("", window, cx));
        }
        self.accounts.editing = None;
    }
}

impl Shell {
    fn connect_state(&mut self) -> Option<&mut Connect> {
        self.providers_state().map(|providers| &mut providers.connect)
    }

    /// Enter in the key or code box: whichever the open panel shows.
    fn submit_connect(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(provider) = self.open_provider() else { return };
        match self.connect_state().and_then(|connect| connect.started.clone()) {
            Some(_) => self.submit_code(provider, window, cx),
            None => self.connect_key(provider, window, cx),
        }
    }

    /// The route the open row shows.
    fn connect_key(&mut self, provider: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(connect) = self.connect_state() else { return };
        let key = connect.key.read(cx).value().trim().to_string();
        if key.is_empty() || connect.pending.is_some() {
            return;
        }
        connect.pending = Some(Pending::Connect);
        connect.error = None;
        cx.notify();
        let client = self.client.clone();
        cx.spawn_in(window, async move |this, cx| {
            let saved = client.set_provider_key(&provider, &key).await;
            let providers = client.providers().await;
            this.update_in(cx, |this, window, cx| {
                this.connected(provider, (saved, providers), window, cx)
            })
            .ok();
        })
        .detach();
    }

    /// Says how connecting went, from the providers as the engine reads them after.
    fn connected(&mut self, provider: String, outcome: Outcome, window: &mut Window, cx: &mut Context<Self>) {
        let (saved, providers) = outcome;
        if let Ok(providers) = providers {
            self.put_providers(providers, cx);
        }
        let name = self.provider_name(&provider);
        let now = self
            .providers
            .iter()
            .any(|known| known.id == provider && known.connected);
        let failed = match (saved, now) {
            (Err(_), _) => Some(t_with("drift.provider.connectFailed", &[("provider", &name)])),
            (Ok(()), false) => Some(t_with("drift.provider.savedUnavailable", &[("provider", &name)])),
            (Ok(()), true) => None,
        };
        let Some(connect) = self.connect_state() else { return };
        connect.pending = None;
        connect.started = None;
        connect.error = failed.clone();
        let inputs = [connect.key.clone(), connect.code.clone()];
        match failed {
            Some(text) => self.provider_notice(Tone::Error, text, cx),
            None => {
                for input in inputs {
                    input.update(cx, |input, cx| input.set_value("", window, cx));
                }
                let said = t_with("drift.provider.connected", &[("provider", &name)]);
                self.provider_notice(Tone::Success, said, cx);
            }
        }
    }

    fn start_sign_in(&mut self, provider: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(connect) = self.connect_state() else { return };
        let Some(mode) = methods(&provider).get(connect.method).and_then(|method| method.mode) else {
            return;
        };
        connect.pending = Some(Pending::Connect);
        connect.error = None;
        cx.notify();
        let client = self.client.clone();
        cx.spawn_in(window, async move |this, cx| {
            let started = client.start_oauth(&provider, mode).await;
            let auto = this
                .update(cx, |this, cx| this.signing_in(&provider, started, cx))
                .ok()
                .flatten();
            let Some(state) = auto else { return };
            let finished = client.finish_oauth(&provider, String::new(), Some(state)).await;
            let providers = client.providers().await;
            this.update_in(cx, |this, window, cx| {
                this.connected(provider, (finished, providers), window, cx)
            })
            .ok();
        })
        .detach();
    }

    /// Opens the sign-in page; for a flow the engine finishes itself, the state to wait on.
    fn signing_in(
        &mut self,
        provider: &str,
        started: Result<OAuthStarted, Error>,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        let started = match started {
            Ok(started) => started,
            Err(_) => {
                let name = self.provider_name(provider);
                let connect = self.connect_state()?;
                connect.pending = None;
                connect.error = Some(t("drift.provider.signInStartFailed").into());
                let said = t_with("drift.provider.signInStartFailedFor", &[("provider", &name)]);
                self.provider_notice(Tone::Error, said, cx);
                return None;
            }
        };
        cx.open_url(&started.url);
        let auto = started.method == "auto";
        let state = started.state.clone();
        let connect = self.connect_state()?;
        connect.started = Some(started);
        if !auto {
            connect.pending = None;
        }
        cx.notify();
        auto.then_some(state)
    }

    fn submit_code(&mut self, provider: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(connect) = self.connect_state() else { return };
        let code = connect.code.read(cx).value().trim().to_string();
        if code.is_empty() || connect.pending.is_some() {
            return;
        }
        let state = connect.started.as_ref().map(|started| started.state.clone());
        connect.pending = Some(Pending::Connect);
        connect.error = None;
        cx.notify();
        let client = self.client.clone();
        cx.spawn_in(window, async move |this, cx| {
            let finished = client.finish_oauth(&provider, code, state).await;
            let providers = client.providers().await;
            this.update_in(cx, |this, window, cx| {
                this.connected(provider, (finished, providers), window, cx)
            })
            .ok();
        })
        .detach();
    }

    fn disconnect(&mut self, provider: String, cx: &mut Context<Self>) {
        let Some(connect) = self.connect_state() else { return };
        connect.pending = Some(Pending::Disconnect);
        connect.error = None;
        cx.notify();
        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            let removed = client.disconnect_provider(&provider).await;
            let providers = client.providers().await;
            this.update(cx, |this, cx| {
                if let Ok(providers) = providers {
                    this.put_providers(providers, cx);
                }
                if let Some(connect) = this.connect_state() {
                    connect.pending = None;
                }
                let name = this.provider_name(&provider);
                let still = this
                    .providers
                    .iter()
                    .any(|known| known.id == provider && known.connected);
                let (tone, key) = match (removed, still) {
                    (Err(_), _) => (Tone::Error, "drift.provider.disconnectFailed"),
                    (Ok(()), true) => (Tone::Warning, "drift.provider.credentialRemovedStillConnected"),
                    (Ok(()), false) => (Tone::Success, "drift.provider.disconnected"),
                };
                this.provider_notice(tone, t_with(key, &[("provider", &name)]), cx);
            })
            .ok();
        })
        .detach();
    }

    fn pick_method(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(connect) = self.connect_state() {
            connect.method = index;
            connect.started = None;
            connect.error = None;
            cx.notify();
        }
    }

    fn cancel_sign_in(&mut self, cx: &mut Context<Self>) {
        if let Some(connect) = self.connect_state() {
            connect.started = None;
            connect.pending = None;
            cx.notify();
        }
    }

    fn copy_sign_in_link(&mut self, cx: &mut Context<Self>) {
        let Some(connect) = self.connect_state() else { return };
        let Some(url) = connect.started.as_ref().map(|started| started.url.clone()) else {
            return;
        };
        connect.copied = true;
        cx.write_to_clipboard(ClipboardItem::new_string(url));
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(1600))
                .await;
            this.update(cx, |this, cx| {
                if let Some(connect) = this.connect_state() {
                    connect.copied = false;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }
}

/// A rounded tab of the panel: a route or a sign-in method.
pub fn tab(id: impl Into<ElementId>, active: bool) -> Stateful<Div> {
    let tab = div()
        .id(id)
        .flex()
        .items_center()
        .gap(px(6.))
        .rounded_full()
        .border_1()
        .px(px(12.))
        .py(px(4.))
        .text_size(text_px(12.))
        .cursor_pointer();
    match active {
        true => tab
            .border_color(color::accent().opacity(0.5))
            .bg(color::accent().opacity(0.1))
            .text_color(color::ink()),
        false => tab
            .border_color(color::edge())
            .text_color(color::ink_faint())
            .hover(|tab| tab.border_color(color::edge_strong()).text_color(color::ink_muted())),
    }
}

pub fn render(
    connect: &Connect,
    provider: &ProviderStatus,
    tabs: Option<Vec<AnyElement>>,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let methods = methods(&provider.id);
    let method = methods.get(connect.method).unwrap_or(&methods[0]);
    let signed_in = provider.accounts.iter().any(|account| account.signed_in);
    let top = match tabs.is_some() || methods.len() > 1 || provider.connected {
        true => Some(top_row(connect, provider, &methods, tabs, cx)),
        false => None,
    };
    let body = match method.mode {
        None => key_row(connect, provider, signed_in, cx),
        Some(_) => sign_in(connect, provider, method, signed_in, cx),
    };
    let error = connect.error.clone().map(|error| {
        div()
            .rounded(corner_px(6.))
            .border_1()
            .border_color(color::danger().opacity(0.3))
            .bg(color::danger().opacity(0.05))
            .px(px(10.))
            .py(px(8.))
            .text_size(text_px(12.))
            .text_color(color::danger())
            .child(error)
    });
    let accounts = match signed_in {
        true => Some(super::accounts::render(&connect.accounts, provider, cx)),
        false => None,
    };
    div()
        .mx(px(12.))
        .mb(px(12.))
        .flex()
        .flex_col()
        .gap(px(12.))
        .rounded(corner_px(8.))
        .border_1()
        .border_color(color::edge())
        .bg(color::surface().opacity(0.55))
        .p(px(12.))
        .children(top)
        .child(body)
        .children(accounts)
        .children(error)
        .into_any_element()
}

fn top_row(
    connect: &Connect,
    provider: &ProviderStatus,
    methods: &[Method],
    tabs: Option<Vec<AnyElement>>,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let method_tabs = (methods.len() > 1).then(|| {
        methods.iter().enumerate().map(|(index, method)| {
            let label: SharedString = match method.mode {
                Some(_) => method.label.into(),
                None => t("provider.connect.method.apiKey").into(),
            };
            tab(SharedString::from(format!("method-{index}")), index == connect.method)
                .child(label)
                .on_click(cx.listener(move |shell, _, _, cx| shell.pick_method(index, cx)))
        })
    });
    let disconnect = provider.connected.then(|| {
        let label = match connect.pending {
            Some(Pending::Disconnect) => t("drift.provider.disconnecting"),
            _ => t("common.disconnect"),
        };
        let button = control::button("provider-disconnect", label, control::Tone::Danger);
        let id = provider.id.clone();
        match connect.pending {
            Some(_) => control::disabled(button),
            None => button.on_click(cx.listener(move |shell, _, _, cx| shell.disconnect(id.clone(), cx))),
        }
    });
    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .child(
            div()
                .flex()
                .flex_1()
                .min_w_0()
                .flex_wrap()
                .gap(px(6.))
                .children(tabs.unwrap_or_default())
                .children(method_tabs.into_iter().flatten()),
        )
        .children(disconnect)
        .into_any_element()
}

fn field(input: &Entity<InputState>) -> impl IntoElement {
    div()
        .flex_1()
        .min_w_0()
        .text_size(text_px(14.))
        .child(Input::new(input))
}

fn key_row(connect: &Connect, provider: &ProviderStatus, signed_in: bool, cx: &mut Context<Shell>) -> AnyElement {
    let label = match (connect.pending == Some(Pending::Connect), signed_in, provider.connected) {
        (true, _, _) => "provider.connect.status.inProgress",
        (false, true, _) => "drift.provider.accounts.addKey",
        (false, false, true) => "common.save",
        (false, false, false) => "common.connect",
    };
    let empty = connect.key.read(cx).value().trim().is_empty();
    let button = control::button("provider-key", t(label), control::Tone::Solid);
    let id = provider.id.clone();
    let button = match connect.pending.is_some() || empty {
        true => control::disabled(button),
        false => button.on_click(cx.listener(move |shell, _, window, cx| shell.connect_key(id.clone(), window, cx))),
    };
    div()
        .flex()
        .gap(px(8.))
        .child(field(&connect.key))
        .child(button)
        .into_any_element()
}

fn sign_in(
    connect: &Connect,
    provider: &ProviderStatus,
    method: &Method,
    signed_in: bool,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let Some(started) = connect.started.as_ref() else {
        let label: SharedString = match (connect.pending.is_some(), signed_in) {
            (true, _) => t("provider.connect.status.waiting").into(),
            (false, true) => t("drift.provider.accounts.add").into(),
            (false, false) => t_with("drift.provider.signInWith", &[("method", method.label)]).into(),
        };
        let button = control::button("provider-sign-in", label, control::Tone::Solid);
        let id = provider.id.clone();
        let button = match connect.pending {
            Some(_) => control::disabled(button),
            None => {
                button.on_click(cx.listener(move |shell, _, window, cx| shell.start_sign_in(id.clone(), window, cx)))
            }
        };
        return div().flex().child(button).into_any_element();
    };
    let hint = authorization_hint(connect, started, cx);
    let code_row = (started.method == "code").then(|| {
        let label = match connect.pending {
            Some(_) => t("provider.connect.status.inProgress"),
            None => t("common.submit"),
        };
        let empty = connect.code.read(cx).value().trim().is_empty();
        let button = control::button("provider-code", label, control::Tone::Solid);
        let id = provider.id.clone();
        let button = match connect.pending.is_some() || empty {
            true => control::disabled(button),
            false => {
                button.on_click(cx.listener(move |shell, _, window, cx| shell.submit_code(id.clone(), window, cx)))
            }
        };
        div().flex().gap(px(8.)).child(field(&connect.code)).child(button)
    });
    let waiting = (started.method == "auto" && connect.pending.is_some()).then(|| {
        div()
            .text_size(text_px(12.))
            .text_color(color::ink_faint())
            .child(t("provider.connect.status.waiting"))
    });
    div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .child(hint)
        .children(code_row)
        .children(waiting)
        .into_any_element()
}

/// What to do in the browser: a device code to enter, or to finish or paste; then open again, copy, or cancel.
fn authorization_hint(connect: &Connect, started: &OAuthStarted, cx: &mut Context<Shell>) -> AnyElement {
    let said = match (&started.user_code, started.method.as_str()) {
        (Some(code), _) => {
            let copy = code.clone();
            div()
                .flex()
                .items_center()
                .gap(px(12.))
                .child(
                    div()
                        .text_size(text_px(12.))
                        .text_color(color::ink_muted())
                        .child(t("drift.provider.enterCode")),
                )
                .child(control::hinted(
                    div()
                        .id("provider-device-code")
                        .rounded(corner_px(6.))
                        .border_1()
                        .border_color(color::edge())
                        .bg(color::overlay().opacity(0.6))
                        .px(px(10.))
                        .py(px(4.))
                        .font_family(crate::design::type_::code_font())
                        .text_size(text_px(14.))
                        .cursor_pointer()
                        .child(code.clone())
                        .on_click(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(copy.clone()))),
                    t("drift.provider.copyCode"),
                ))
                .into_any_element()
        }
        (None, "code") => line(t("drift.provider.pasteCode")).into_any_element(),
        (None, _) => line(t("drift.provider.finishInBrowser")).into_any_element(),
    };
    let url = started.url.clone();
    let copied = match connect.copied {
        true => t("drift.provider.linkCopied"),
        false => t("drift.provider.copyLink"),
    };
    div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .child(said)
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(12.))
                .child(
                    link("provider-open-again", t("drift.provider.openAgain"))
                        .on_click(move |_, _, cx| cx.open_url(&url)),
                )
                .child(
                    link("provider-copy-link", copied)
                        .on_click(cx.listener(|shell, _, _, cx| shell.copy_sign_in_link(cx))),
                )
                .child(
                    link("provider-cancel", t("common.cancel"))
                        .on_click(cx.listener(|shell, _, _, cx| shell.cancel_sign_in(cx))),
                ),
        )
        .into_any_element()
}

fn line(text: &'static str) -> impl IntoElement {
    div().text_size(text_px(12.)).text_color(color::ink_muted()).child(text)
}

fn link(id: &'static str, text: &'static str) -> Stateful<Div> {
    div()
        .id(id)
        .text_size(text_px(12.))
        .text_color(color::ink_faint())
        .cursor_pointer()
        .hover(|link| link.text_color(color::ink()).underline())
        .child(text)
}
