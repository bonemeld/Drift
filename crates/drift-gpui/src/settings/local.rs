//! Local servers: LM Studio's models and whether each is loaded large enough, and Ollama's address, models and the
//! largest window they run with.

use drift_engine::api::local_servers::{LocalServer, LocalServerInput};
use drift_engine::api::providers::ProviderStatus;
use drift_engine::llm::catalog::Model;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::Button;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::{
    AnyElement, AppContext as _, Context, Entity, Hsla, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
};

use super::providers::Tone;
use crate::app::Shell;
use crate::design::{color, control, corner_px, px, text_px};
use crate::i18n::{t, t_with};

/// LM Studio models loaded with less than this are not offered.
const LM_STUDIO_MINIMUM: u64 = 32_768;
/// Windows offered as Ollama's limit, in tokens; 0 runs each model at the full window it was trained for.
const LIMITS: [u64; 7] = [0, 8_192, 16_384, 32_768, 65_536, 131_072, 262_144];

pub struct Local {
    token: Entity<InputState>,
    address: Entity<InputState>,
    /// Ollama's address and limit, once the engine said.
    server: Option<LocalServer>,
    pending: bool,
}

impl Local {
    pub fn new(window: &mut Window, cx: &mut Context<Shell>) -> Self {
        let token = cx.new(|cx| {
            InputState::new(window, cx)
                .masked(true)
                .placeholder(t("drift.lmStudio.apiToken"))
        });
        let address = cx.new(|cx| InputState::new(window, cx));
        cx.subscribe_in(&token, window, |shell, _, event: &InputEvent, window, cx| match event {
            InputEvent::Change => cx.notify(),
            InputEvent::PressEnter { .. } => shell.save_lm_studio_token(window, cx),
            _ => {}
        })
        .detach();
        cx.subscribe_in(&address, window, |shell, _, event: &InputEvent, _, cx| {
            if let InputEvent::PressEnter { .. } = event {
                shell.save_ollama(None, cx);
            }
        })
        .detach();
        Self {
            token,
            address,
            server: None,
            pending: false,
        }
    }
}

/// `32K`, `128K`, `1.5K`.
fn context_size(tokens: u64) -> String {
    match (tokens < 1024, tokens % 1024) {
        (true, _) => tokens.to_string(),
        (false, 0) => format!("{}K", tokens / 1024),
        (false, _) => format!("{:.1}K", tokens as f64 / 1024.),
    }
}

impl Shell {
    fn local_state(&mut self) -> Option<&mut Local> {
        self.providers_state().map(|providers| &mut providers.local)
    }

    /// Reads where Ollama listens, for its panel.
    pub(super) fn read_ollama(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let client = self.client.clone();
        cx.spawn_in(window, async move |this, cx| {
            let Ok(server) = client.local_server("ollama").await else {
                return;
            };
            this.update_in(cx, |this, window, cx| {
                let Some(local) = this.local_state() else { return };
                let typed = match server.address == server.default_address {
                    true => String::new(),
                    false => server.address.clone(),
                };
                let placeholder = server.default_address.clone();
                local.address.update(cx, |input, cx| {
                    input.set_value(typed, window, cx);
                    input.set_placeholder(placeholder, window, cx);
                });
                local.server = Some(server);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn lm_studio_ready(&self) -> usize {
        let provider = self.providers.iter().find(|provider| provider.id == "lmstudio");
        provider.map_or(0, |provider| {
            provider
                .models
                .values()
                .filter(|model| model.limit.context >= LM_STUDIO_MINIMUM)
                .count()
        })
    }

    fn lm_studio_said(&self) -> (Tone, String) {
        let connected = self
            .providers
            .iter()
            .any(|provider| provider.id == "lmstudio" && provider.connected);
        match connected {
            true => (
                Tone::Success,
                t_with(
                    "drift.lmStudio.refreshed",
                    &[("count", &self.lm_studio_ready().to_string())],
                ),
            ),
            false => (Tone::Warning, t("drift.lmStudio.unavailable").into()),
        }
    }

    fn refresh_lm_studio(&mut self, cx: &mut Context<Self>) {
        let Some(local) = self.local_state() else { return };
        local.pending = true;
        cx.notify();
        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            let providers = client.providers().await;
            this.update(cx, |this, cx| {
                if let Some(local) = this.local_state() {
                    local.pending = false;
                }
                let (tone, said) = match providers {
                    Ok(providers) => {
                        this.put_providers(providers, cx);
                        this.lm_studio_said()
                    }
                    Err(_) => (Tone::Error, t("drift.lmStudio.refreshFailed").into()),
                };
                this.provider_notice(tone, said, cx);
            })
            .ok();
        })
        .detach();
    }

    fn save_lm_studio_token(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(local) = self.local_state() else { return };
        let token = local.token.read(cx).value().trim().to_string();
        if token.is_empty() || local.pending {
            return;
        }
        local.pending = true;
        cx.notify();
        let client = self.client.clone();
        cx.spawn_in(window, async move |this, cx| {
            let saved = client.set_provider_key("lmstudio", &token).await;
            let providers = client.providers().await;
            this.update_in(cx, |this, window, cx| {
                if let Ok(providers) = providers {
                    this.put_providers(providers, cx);
                }
                let Some(local) = this.local_state() else { return };
                local.pending = false;
                let input = local.token.clone();
                let (tone, said) = match saved {
                    Ok(()) => {
                        input.update(cx, |input, cx| input.set_value("", window, cx));
                        this.lm_studio_said()
                    }
                    Err(_) => {
                        let name = this.provider_name("lmstudio");
                        (
                            Tone::Error,
                            t_with("drift.provider.connectFailed", &[("provider", &name)]),
                        )
                    }
                };
                this.provider_notice(tone, said, cx);
            })
            .ok();
        })
        .detach();
    }

    /// Saves Ollama's address, and `limit` when given, else the limit it has.
    fn save_ollama(&mut self, limit: Option<u64>, cx: &mut Context<Self>) {
        let Some(local) = self.local_state() else { return };
        let Some(server) = &local.server else { return };
        if local.pending {
            return;
        }
        let address = local.address.read(cx).value().trim().to_string();
        let input = LocalServerInput {
            address: (!address.is_empty()).then_some(address),
            context_limit: limit.or(server.context_limit),
        };
        local.pending = true;
        cx.notify();
        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            let saved = client.set_local_server("ollama", &input).await;
            let providers = client.providers().await;
            this.update(cx, |this, cx| {
                if let Ok(providers) = providers {
                    this.put_providers(providers, cx);
                }
                let ollama = this.providers.iter().find(|provider| provider.id == "ollama");
                let (connected, count) = ollama.map_or((false, 0), |ollama| (ollama.connected, ollama.models.len()));
                let Some(local) = this.local_state() else { return };
                local.pending = false;
                let (tone, said) = match saved {
                    Ok(server) => {
                        let said = match connected {
                            true => (
                                Tone::Success,
                                t_with("drift.ollama.saved", &[("count", &count.to_string())]),
                            ),
                            false => (
                                Tone::Warning,
                                t_with("drift.ollama.unavailable", &[("address", &server.address)]),
                            ),
                        };
                        local.server = Some(server);
                        said
                    }
                    Err(error) => (
                        Tone::Error,
                        t_with("drift.ollama.saveFailed", &[("reason", &error.to_string())]),
                    ),
                };
                this.provider_notice(tone, said, cx);
            })
            .ok();
        })
        .detach();
    }
}

fn panel() -> gpui_kit::Div {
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
        .text_size(text_px(12.))
}

fn warning(text: String) -> impl IntoElement {
    div()
        .rounded(corner_px(6.))
        .border_1()
        .border_color(color::warn().opacity(0.3))
        .bg(color::warn().opacity(0.1))
        .px(px(10.))
        .py(px(8.))
        .text_color(color::warn())
        .child(text)
}

fn pill(text: String, ink: Hsla, tinted: bool) -> impl IntoElement {
    div()
        .flex_shrink_0()
        .rounded_full()
        .border_1()
        .border_color(if tinted { ink.opacity(0.25) } else { color::edge() })
        .bg(if tinted {
            ink.opacity(0.1)
        } else {
            gpui_kit::transparent_black()
        })
        .px(px(6.))
        .py(px(2.))
        .text_size(text_px(10.))
        .text_color(ink)
        .child(text)
}

/// Models listed in a short scrolling box, each with what is said beside it.
fn model_list(id: &'static str, rows: Vec<AnyElement>) -> impl IntoElement {
    div()
        .id(id)
        .flex()
        .flex_col()
        .gap(px(4.))
        .max_h(px(208.))
        .overflow_y_scroll()
        .children(rows)
}

fn model_row(name: String, detail: Option<String>, beside: Vec<AnyElement>) -> AnyElement {
    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .rounded(corner_px(6.))
        .border_1()
        .border_color(color::edge())
        .bg(color::overlay().opacity(0.35))
        .px(px(10.))
        .py(px(8.))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .child(div().truncate().text_color(color::ink()).child(name))
                .children(detail.map(|detail| {
                    div()
                        .truncate()
                        .text_size(text_px(10.4))
                        .text_color(color::ink_faint())
                        .child(detail)
                })),
        )
        .children(beside)
        .into_any_element()
}

fn sorted(provider: Option<&ProviderStatus>) -> Vec<&Model> {
    let mut models: Vec<&Model> = provider.map_or_else(Vec::new, |provider| provider.models.values().collect());
    models.sort_by(|a, b| a.name.cmp(&b.name));
    models
}

pub fn lm_studio(shell: &Shell, local: &Local, cx: &mut Context<Shell>) -> AnyElement {
    let provider = shell.providers.iter().find(|provider| provider.id == "lmstudio");
    let connected = provider.is_some_and(|provider| provider.connected);
    let models = sorted(provider);
    let ready = shell.lm_studio_ready();
    let found = match connected {
        false => vec![warning(t("drift.lmStudio.unavailable").into()).into_any_element()],
        true => {
            let rows = models
                .iter()
                .map(|model| {
                    let context = model.limit.context;
                    let (label, ink, tinted) = match (context >= LM_STUDIO_MINIMUM, context > 0) {
                        (true, _) => ("drift.lmStudio.modelReady", color::ok(), true),
                        (false, true) => ("drift.lmStudio.contextTooSmall", color::warn(), true),
                        (false, false) => ("drift.lmStudio.notLoaded", color::ink_faint(), false),
                    };
                    let beside = vec![
                        div()
                            .text_size(text_px(10.4))
                            .text_color(color::ink_faint())
                            .child(context_size(context))
                            .into_any_element(),
                        pill(t(label).into(), ink, tinted).into_any_element(),
                    ];
                    model_row(model.name.clone(), Some(model.id.clone()), beside)
                })
                .collect();
            let counts = div()
                .flex()
                .items_center()
                .justify_between()
                .child(div().text_color(color::ink_muted()).child(t_with(
                    "drift.lmStudio.discovered",
                    &[("count", &models.len().to_string())],
                )))
                .child(pill(
                    t_with("drift.lmStudio.ready", &[("count", &ready.to_string())]),
                    color::ok(),
                    true,
                ));
            let none = (ready == 0).then(|| warning(t("drift.lmStudio.noReady").into()).into_any_element());
            let mut found = vec![
                counts.into_any_element(),
                model_list("lmstudio-models", rows).into_any_element(),
            ];
            found.extend(none);
            found
        }
    };
    let refresh_label = match local.pending {
        true => t("common.loading"),
        false => t("drift.lmStudio.refresh"),
    };
    let refresh = control::button("lmstudio-refresh", refresh_label, control::Tone::Solid);
    let refresh = match local.pending {
        true => control::disabled(refresh),
        false => refresh.on_click(cx.listener(|shell, _, _, cx| shell.refresh_lm_studio(cx))),
    };
    let empty = local.token.read(cx).value().trim().is_empty();
    let save = control::button("lmstudio-token", t("common.save"), control::Tone::Plain);
    let save = match local.pending || empty {
        true => control::disabled(save),
        false => save.on_click(cx.listener(|shell, _, window, cx| shell.save_lm_studio_token(window, cx))),
    };
    panel()
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .text_color(color::ink_muted())
                .child(t("drift.lmStudio.description"))
                .child(
                    div()
                        .rounded(corner_px(6.))
                        .border_1()
                        .border_color(color::edge())
                        .bg(color::overlay().opacity(0.5))
                        .px(px(8.))
                        .py(px(6.))
                        .font_family(crate::design::type_::code_font())
                        .text_size(text_px(10.9))
                        .text_color(color::ink_faint())
                        .child("http://127.0.0.1:1234"),
                ),
        )
        .children(found)
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap(px(8.))
                .child(refresh)
                .child(
                    div()
                        .flex_1()
                        .min_w(px(176.))
                        .text_size(text_px(14.))
                        .child(Input::new(&local.token)),
                )
                .child(save),
        )
        .into_any_element()
}

pub fn ollama(shell: &Shell, local: &Local, cx: &mut Context<Shell>) -> AnyElement {
    let provider = shell.providers.iter().find(|provider| provider.id == "ollama");
    let connected = provider.is_some_and(|provider| provider.connected);
    let models = sorted(provider);
    let address = local
        .server
        .as_ref()
        .map_or_else(String::new, |server| server.address.clone());
    let found = match connected {
        false => vec![warning(t_with("drift.ollama.unavailable", &[("address", &address)])).into_any_element()],
        true => {
            let rows = models
                .iter()
                .map(|model| {
                    let window = match model.limit.context {
                        0 => t("drift.ollama.windowUnknown").to_string(),
                        context => context_size(context),
                    };
                    let beside = vec![
                        div()
                            .text_size(text_px(10.4))
                            .text_color(color::ink_faint())
                            .child(window)
                            .into_any_element(),
                    ];
                    model_row(model.name.clone(), None, beside)
                })
                .collect();
            vec![
                div()
                    .text_color(color::ink_muted())
                    .child(t_with("drift.ollama.found", &[("count", &models.len().to_string())]))
                    .into_any_element(),
                model_list("ollama-models", rows).into_any_element(),
            ]
        }
    };
    let save_label = match local.pending {
        true => t("common.loading"),
        false => t("common.save"),
    };
    let save = control::button("ollama-save", save_label, control::Tone::Solid);
    let save = match local.pending || local.server.is_none() {
        true => control::disabled(save),
        false => save.on_click(cx.listener(|shell, _, _, cx| shell.save_ollama(None, cx))),
    };
    panel()
        .child(
            div()
                .text_color(color::ink_muted())
                .child(t("drift.ollama.description")),
        )
        .children(found)
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(div().text_color(color::ink()).child(t("drift.ollama.address")))
                .child(
                    div()
                        .flex()
                        .gap(px(8.))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(176.))
                                .text_size(text_px(14.))
                                .child(Input::new(&local.address)),
                        )
                        .child(save),
                ),
        )
        .child(limit_row(local, cx))
        .into_any_element()
}

fn limit_label(tokens: u64) -> SharedString {
    match tokens {
        0 => t("drift.ollama.limit.full").into(),
        tokens => context_size(tokens).into(),
    }
}

fn limit_row(local: &Local, cx: &mut Context<Shell>) -> impl IntoElement {
    let limit = local
        .server
        .as_ref()
        .and_then(|server| server.context_limit)
        .unwrap_or(0);
    // A limit set by hand in drift.json is offered too, so the list can show it.
    let mut offered = LIMITS.to_vec();
    if !offered.contains(&limit) {
        offered.push(limit);
        offered.sort_unstable();
    }
    let shell = cx.entity().downgrade();
    let picker = Button::new("ollama-limit")
        .outline()
        .small()
        .label(limit_label(limit))
        .dropdown_caret(true)
        .dropdown_menu_with_anchor(gpui_kit::Anchor::TopRight, move |menu, _, _| {
            offered.iter().fold(menu.min_w(px(176.)), |menu, &tokens| {
                let shell = shell.clone();
                let item = PopupMenuItem::new(limit_label(tokens))
                    .checked(tokens == limit)
                    .on_click(move |_, _, cx| {
                        shell.update(cx, |shell, cx| shell.save_ollama(Some(tokens), cx)).ok();
                    });
                menu.item(item)
            })
        });
    div()
        .id("ollama-limit-row")
        .flex()
        .items_center()
        .gap(px(12.))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .child(div().text_color(color::ink()).child(t("drift.ollama.limit.title")))
                .child(
                    div()
                        .text_size(text_px(10.9))
                        .text_color(color::ink_faint())
                        .child(t("drift.ollama.limit.description")),
                ),
        )
        .child(picker)
}
