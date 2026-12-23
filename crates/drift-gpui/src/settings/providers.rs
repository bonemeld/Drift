//! Providers: every provider in the catalog, a maker's routes together under one row, connected ones first; a row
//! opens to connect it, sign in, or manage its accounts.

use drift_engine::api::providers::ProviderStatus;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::{
    AnyElement, AppContext as _, Context, Entity, FontWeight, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, Window, div,
    prelude::FluentBuilder as _, svg,
};

use super::connect::{self, Connect};
use super::{local, options};
use crate::app::Shell;
use crate::design::{color, corner_px, icon_px, px, text_px};
use crate::i18n::t;
use crate::modal::Modal;

/// Shown first until anything is connected: subscription sign-ins, then a free local runner.
const SUGGESTED: [&str; 4] = ["anthropic", "openai", "google", "ollama"];

#[derive(Clone, Copy, PartialEq)]
pub enum Tone {
    Success,
    Warning,
    Error,
}

pub struct Providers {
    query: Entity<InputState>,
    /// The row open, by its maker's id.
    expanded: Option<String>,
    /// The route chosen among an open maker's several.
    route: Option<String>,
    notice: Option<(Tone, String)>,
    pub connect: Connect,
    pub local: local::Local,
    pub options: options::Options,
    _typing: Subscription,
}

impl Providers {
    pub fn new(window: &mut Window, cx: &mut Context<Shell>) -> Self {
        let query = cx.new(|cx| InputState::new(window, cx).placeholder(t("dialog.provider.search.placeholder")));
        let typing = cx.subscribe(&query, |_, _, event: &InputEvent, cx| {
            if let InputEvent::Change = event {
                cx.notify();
            }
        });
        Self {
            query,
            expanded: None,
            route: None,
            notice: None,
            connect: Connect::new(window, cx),
            local: local::Local::new(window, cx),
            options: Default::default(),
            _typing: typing,
        }
    }

    /// The route the open row shows, by id.
    pub fn shown_route(&self, all: &[ProviderStatus]) -> Option<String> {
        let expanded = self.expanded.as_deref()?;
        let entries = entries(all);
        let entry = entries.iter().find(|entry| entry.id == expanded)?;
        shown(&entry.routes, self.route.as_deref()).map(|route| route.id.clone())
    }
}

/// The route chosen, else the first connected one, else the first.
fn shown<'a>(routes: &[&'a ProviderStatus], chosen: Option<&str>) -> Option<&'a ProviderStatus> {
    routes
        .iter()
        .find(|route| Some(route.id.as_str()) == chosen)
        .or_else(|| routes.iter().find(|route| route.connected))
        .or_else(|| routes.first())
        .copied()
}

/// One row: a provider, or a maker's regions and plans together.
struct Entry<'a> {
    id: &'a str,
    name: &'a str,
    routes: Vec<&'a ProviderStatus>,
}

impl Entry<'_> {
    fn connected(&self) -> bool {
        self.routes.iter().any(|route| route.connected)
    }

    fn matches(&self, needle: &str) -> bool {
        let holds = |text: &str| text.to_lowercase().contains(needle);
        holds(self.name) || holds(self.id) || self.routes.iter().any(|route| holds(&route.name) || holds(&route.id))
    }
}

/// Pay-as-you-go before the plan, the global endpoint before China's.
fn route_rank(provider: &ProviderStatus) -> u8 {
    provider
        .family
        .as_ref()
        .map_or(0, |family| u8::from(family.china) * 2 + u8::from(family.plan))
}

fn entries(providers: &[ProviderStatus]) -> Vec<Entry<'_>> {
    let mut entries: Vec<Entry> = Vec::new();
    for provider in providers {
        let (id, name) = provider
            .family
            .as_ref()
            .map_or((provider.id.as_str(), provider.name.as_str()), |family| {
                (family.id.as_str(), family.name.as_str())
            });
        match entries.iter_mut().find(|entry| entry.id == id) {
            Some(entry) => entry.routes.push(provider),
            None => entries.push(Entry {
                id,
                name,
                routes: vec![provider],
            }),
        }
    }
    for entry in &mut entries {
        entry.routes.sort_by_key(|route| route_rank(route));
    }
    entries.sort_by(|a, b| a.name.cmp(b.name));
    entries
}

impl Shell {
    pub(super) fn providers_state(&mut self) -> Option<&mut Providers> {
        self.settings().map(|settings| &mut settings.providers)
    }

    pub(super) fn provider_notice(&mut self, tone: Tone, text: String, cx: &mut Context<Self>) {
        if let Some(providers) = self.providers_state() {
            providers.notice = Some((tone, text));
            cx.notify();
        }
    }

    /// The route the open row shows, by id.
    pub(super) fn open_provider(&self) -> Option<String> {
        let Some(Modal::Settings(settings)) = &self.modal.open else {
            return None;
        };
        settings.providers.shown_route(&self.providers)
    }

    pub(super) fn provider_name(&self, id: &str) -> String {
        self.providers
            .iter()
            .find(|provider| provider.id == id)
            .map_or_else(|| id.to_string(), |provider| provider.name.clone())
    }

    pub(crate) fn fold_provider_row(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(providers) = self.providers_state() else {
            return;
        };
        providers.expanded = match providers.expanded.as_deref() == Some(id.as_str()) {
            true => None,
            false => Some(id),
        };
        providers.route = None;
        providers.connect.reset(window, cx);
        self.read_open_provider(window, cx);
        cx.notify();
    }

    /// Reads what the open row shows beyond the catalog: Ollama's address, a provider's options.
    fn read_open_provider(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(provider) = self.open_provider() else { return };
        if let Some(providers) = self.providers_state() {
            providers.options = Default::default();
        }
        if provider == "ollama" {
            self.read_ollama(window, cx);
        }
        if options::has_options(&provider) {
            self.read_provider_options(provider, cx);
        }
    }

    fn pick_route(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(providers) = self.providers_state() else {
            return;
        };
        providers.route = Some(id);
        providers.connect.reset(window, cx);
        self.read_open_provider(window, cx);
        cx.notify();
    }
}

pub fn render(shell: &Shell, providers: &Providers, cx: &mut Context<Shell>) -> AnyElement {
    let needle = providers.query.read(cx).value().trim().to_lowercase();
    let entries = entries(&shell.providers);
    let matching: Vec<&Entry> = entries.iter().filter(|entry| entry.matches(&needle)).collect();
    let any_connected = shell.providers.iter().any(|provider| provider.connected);
    let (connected, rest): (Vec<&Entry>, Vec<&Entry>) = matching.into_iter().partition(|entry| entry.connected());
    let suggested: Vec<&Entry> = match !any_connected && needle.is_empty() {
        true => SUGGESTED
            .iter()
            .filter_map(|id| rest.iter().copied().find(|entry| entry.id == *id))
            .collect(),
        false => Vec::new(),
    };
    let rest: Vec<&Entry> = rest
        .into_iter()
        .filter(|entry| !suggested.iter().any(|shown| shown.id == entry.id))
        .collect();
    let more = match suggested.is_empty() {
        true => "drift.settings.providers.notConnected",
        false => "drift.settings.providers.more",
    };
    let nothing = connected.is_empty() && rest.is_empty() && suggested.is_empty();
    let mut rows: Vec<AnyElement> = Vec::new();
    for (label, group) in [
        ("settings.providers.section.connected", &connected),
        ("drift.settings.providers.suggested", &suggested),
        (more, &rest),
    ] {
        if group.is_empty() {
            continue;
        }
        rows.push(heading(label));
        rows.extend(group.iter().map(|entry| row(shell, providers, entry, cx)));
    }
    div()
        .flex()
        .flex_col()
        .gap(px(4.))
        .when(!any_connected, |list| {
            list.child(
                div()
                    .mb(px(12.))
                    .px(px(4.))
                    .text_size(text_px(14.))
                    .text_color(color::ink_muted())
                    .child(t("drift.settings.providers.intro")),
            )
        })
        .child(
            div()
                .mb(px(8.))
                .text_size(text_px(14.))
                .child(Input::new(&providers.query)),
        )
        .children(providers.notice.as_ref().map(|(tone, text)| notice(*tone, text)))
        .children(rows)
        .when(nothing, |list| {
            list.child(
                div()
                    .px(px(12.))
                    .py(px(16.))
                    .text_size(text_px(14.))
                    .text_color(color::ink_faint())
                    .child(t("dialog.provider.empty")),
            )
        })
        .into_any_element()
}

fn heading(label: &'static str) -> AnyElement {
    div()
        .px(px(12.))
        .pt(px(8.))
        .pb(px(4.))
        .text_size(text_px(10.9))
        .text_color(color::ink_faint())
        .child(t(label).to_uppercase())
        .into_any_element()
}

pub fn tone_color(tone: Tone) -> Hsla {
    match tone {
        Tone::Success => color::ok(),
        Tone::Warning => color::warn(),
        Tone::Error => color::danger(),
    }
}

fn notice(tone: Tone, text: &str) -> AnyElement {
    let ink = tone_color(tone);
    div()
        .mb(px(8.))
        .rounded(corner_px(6.))
        .border_1()
        .border_color(ink.opacity(0.35))
        .bg(ink.opacity(0.1))
        .px(px(12.))
        .py(px(8.))
        .text_size(text_px(12.))
        .text_color(ink)
        .child(text.to_string())
        .into_any_element()
}

/// A provider's square mark, as the list and the usage blocks show it.
pub fn mark_tile(provider: &str, size: f32) -> impl IntoElement {
    div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .size(px(size))
        .rounded(corner_px(8.))
        .border_1()
        .border_color(color::edge())
        .bg(color::surface())
        .shadow_sm()
        .child(
            svg()
                .path(crate::assets::provider_mark(provider))
                .size(icon_px(size * 0.56))
                .text_color(color::ink_muted()),
        )
}

fn row(shell: &Shell, providers: &Providers, entry: &Entry, cx: &mut Context<Shell>) -> AnyElement {
    let open = providers.expanded.as_deref() == Some(entry.id);
    let id = entry.id.to_string();
    let chevron = match open {
        true => "icons/chevron-down.svg",
        false => "icons/chevron-right.svg",
    };
    let head = div()
        .id(SharedString::from(format!("provider-{}", entry.id)))
        .flex()
        .items_center()
        .gap(px(12.))
        .rounded(corner_px(12.))
        .px(px(12.))
        .py(px(10.))
        .cursor_pointer()
        .hover(|head| head.bg(color::raised().opacity(0.6)))
        .on_click(cx.listener(move |shell, _, window, cx| shell.fold_provider_row(id.clone(), window, cx)))
        .child(mark_tile(entry.id, 32.))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(text_px(14.))
                .font_weight(FontWeight::MEDIUM)
                .child(entry.name.to_string()),
        )
        .when(entry.connected(), |head| {
            head.child(div().size(px(6.)).flex_shrink_0().rounded_full().bg(color::ok()))
        })
        .child(svg().path(chevron).size(icon_px(14.)).text_color(color::ink_faint()));
    let route = shown(&entry.routes, providers.route.as_deref()).filter(|_| open);
    let panel = route.map(|route| panel(shell, providers, entry, route, cx));
    div()
        .overflow_hidden()
        .rounded(corner_px(12.))
        .border_1()
        .border_color(if open {
            color::edge()
        } else {
            gpui_kit::transparent_black()
        })
        .when(open, |row| row.bg(color::raised().opacity(0.25)))
        .child(head)
        .children(panel.into_iter().flatten())
        .into_any_element()
}

/// What an open row shows: a local server's own panel or the connect panel, then the provider's options.
fn panel(
    shell: &Shell,
    providers: &Providers,
    entry: &Entry,
    route: &ProviderStatus,
    cx: &mut Context<Shell>,
) -> Vec<AnyElement> {
    let main = match route.id.as_str() {
        "lmstudio" => local::lm_studio(shell, &providers.local, cx),
        "ollama" => local::ollama(shell, &providers.local, cx),
        _ => {
            let tabs = (entry.routes.len() > 1).then(|| route_tabs(&entry.routes, Some(route), cx));
            connect::render(&providers.connect, route, tabs, cx)
        }
    };
    let options = (route.connected && options::has_options(&route.id))
        .then(|| options::render(&providers.options, &route.id, cx))
        .flatten();
    std::iter::once(main).chain(options).collect()
}

fn route_tabs(routes: &[&ProviderStatus], shown: Option<&ProviderStatus>, cx: &mut Context<Shell>) -> Vec<AnyElement> {
    routes
        .iter()
        .map(|route| {
            let label = match route
                .family
                .as_ref()
                .map_or((false, false), |family| (family.china, family.plan))
            {
                (true, true) => "drift.providers.route.planChina",
                (true, false) => "drift.providers.route.apiChina",
                (false, true) => "drift.providers.route.plan",
                (false, false) => "drift.providers.route.api",
            };
            let id = route.id.clone();
            let active = shown.is_some_and(|shown| shown.id == route.id);
            connect::tab(SharedString::from(format!("route-{}", route.id)), active)
                .child(t(label))
                .when(route.connected, |tab| {
                    tab.child(div().size(px(6.)).rounded_full().bg(color::ok()))
                })
                .on_click(cx.listener(move |shell, _, window, cx| shell.pick_route(id.clone(), window, cx)))
                .into_any_element()
        })
        .collect()
}
