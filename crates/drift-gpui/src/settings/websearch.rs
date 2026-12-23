//! Web search: which provider answers, the order they are tried in, what each key has left, and the keys.

use std::collections::HashMap;
use std::rc::Rc;

use drift_engine::api::websearch::{SearchKey, WebSearchState};
use drift_engine::websearch::{KeyCheck, KeyState, SearchProvider, WebSearch};
use gpui_kit::{
    AnyElement, Context, Hsla, IntoElement as _, ParentElement as _, SharedString, StatefulInteractiveElement as _,
    Styled as _, Window, div,
};

use super::fields::{self, Look};
use super::panel::{self, Head};
use super::rows::{self, Dropdown};
use super::{Settings, tools};
use crate::app::Shell;
use crate::clock;
use crate::design::color;
use crate::design::control;
use crate::i18n::{t, t_with};

#[derive(Default)]
pub struct Web {
    state: Option<WebSearchState>,
    checks: Vec<KeyCheck>,
    checking: bool,
    /// Keys shown in full, by provider and place.
    shown: HashMap<(String, usize), String>,
}

impl Shell {
    pub fn read_web_search(&mut self, cx: &mut Context<Self>) {
        let client = self.client.clone();
        self.ask(async move { client.web_search().await }, take, cx);
    }

    fn put_web_search(&mut self, chosen: WebSearch, cx: &mut Context<Self>) {
        let client = self.client.clone();
        self.ask(async move { client.put_web_search(&chosen).await }, take, cx);
    }

    fn check_search_keys(&mut self, cx: &mut Context<Self>) {
        let Some(settings) = self.settings() else { return };
        settings.web.checking = true;
        let client = self.client.clone();
        // The button comes back even when the check fails, so the answer is taken as it came.
        self.ask(
            async move { Ok(client.check_search_keys().await) },
            |settings, checked| {
                settings.web.checking = false;
                match checked {
                    Ok(checks) => settings.web.checks = checks,
                    Err(error) => settings.error = Some(error.to_string()),
                }
            },
            cx,
        );
    }

    fn add_search_key(&mut self, provider: String, key: String, cx: &mut Context<Self>) {
        let client = self.client.clone();
        let key = SearchKey { provider, key };
        self.ask(async move { client.add_search_key(&key).await }, take_keys, cx);
    }

    fn remove_search_key(&mut self, provider: String, index: usize, cx: &mut Context<Self>) {
        let client = self.client.clone();
        self.ask(
            async move { client.remove_search_key(&provider, index).await },
            take_keys,
            cx,
        );
    }

    /// Shows a saved key in full, or hides it again.
    fn show_search_key(&mut self, provider: String, index: usize, cx: &mut Context<Self>) {
        let Some(settings) = self.settings() else { return };
        let at = (provider, index);
        if settings.web.shown.remove(&at).is_some() {
            return cx.notify();
        }
        let client = self.client.clone();
        let provider = at.0.clone();
        self.ask(
            async move { client.search_key(&provider, index).await },
            |settings, full| {
                settings.web.shown.insert(at, full.key);
            },
            cx,
        );
    }
}

fn take(settings: &mut Settings, state: WebSearchState) {
    settings.web.state = Some(state);
}

/// A changed list of keys moves their places, which checks and shown keys go by.
fn take_keys(settings: &mut Settings, state: WebSearchState) {
    settings.web.checks.clear();
    settings.web.shown.clear();
    take(settings, state);
}

/// The providers in the order `auto` tries them: the saved order, then the rest as the engine lists them.
fn ordered(state: &WebSearchState) -> Vec<&SearchProvider> {
    let order = &state.settings.order;
    let mut providers: Vec<&SearchProvider> = state.providers.iter().collect();
    providers.sort_by_key(|provider| order.iter().position(|id| *id == provider.id).unwrap_or(order.len()));
    providers
}

pub fn render(settings: &Settings, window: &mut Window, cx: &mut Context<Shell>) -> Option<AnyElement> {
    let state = settings.web.state.as_ref()?;
    let mut lines = vec![provider_row(state, cx)];
    if state.settings.provider != "off" {
        lines.push(credits_row(settings.web.checking, cx));
        let providers = ordered(state);
        let ids: Vec<String> = providers.iter().map(|provider| provider.id.clone()).collect();
        for (at, provider) in providers.into_iter().enumerate() {
            let earlier = (at > 0 && state.settings.provider == "auto").then(|| {
                let mut order = ids.clone();
                order.swap(at - 1, at);
                WebSearch {
                    order,
                    ..state.settings.clone()
                }
            });
            lines.push(keys_row(provider, earlier, settings, window, cx));
        }
    }
    Some(rows::group(t("drift.settings.webSearch"), lines))
}

fn provider_row(state: &WebSearchState, cx: &mut Context<Shell>) -> AnyElement {
    let named = |provider: &SearchProvider| (provider.id.clone().into(), provider.name.clone().into());
    let options = [("auto".into(), t("drift.settings.webSearch.auto").into())]
        .into_iter()
        .chain(state.providers.iter().map(named))
        .chain([("off".into(), t("drift.settings.webSearch.off").into())])
        .collect();
    let dropdown = Dropdown {
        options,
        selected: vec![state.settings.provider.clone().into()],
        label: None,
    };
    let order = state.settings.order.clone();
    rows::row(
        "web-search",
        t("drift.settings.webSearch.provider.title"),
        t("drift.settings.webSearch.provider.description"),
    )
    .child(rows::dropdown(
        "web-search-picker",
        dropdown,
        Rc::new(move |shell, key, cx| {
            let chosen = WebSearch {
                provider: key.to_string(),
                order: order.clone(),
            };
            shell.put_web_search(chosen, cx);
        }),
        cx,
    ))
    .into_any_element()
}

fn credits_row(checking: bool, cx: &mut Context<Shell>) -> AnyElement {
    let label = match checking {
        true => "drift.settings.webSearch.credits.checking",
        false => "drift.settings.webSearch.credits.check",
    };
    let button = rows::button("web-search-check", t(label));
    let button = match checking {
        true => control::disabled(button),
        false => button.on_click(cx.listener(|shell, _, _, cx| shell.check_search_keys(cx))),
    };
    rows::row(
        "web-search-credits",
        t("drift.settings.webSearch.credits.title"),
        t("drift.settings.webSearch.credits.description"),
    )
    .child(button)
    .into_any_element()
}

/// Where a provider's keys come from, or how many it has.
fn provider_note(provider: &SearchProvider) -> String {
    match provider.keys.len() {
        _ if !provider.built_in => t("drift.settings.webSearch.plugin").into(),
        _ if provider.from_environment => t("drift.settings.webSearch.environment").into(),
        0 => t("drift.settings.webSearch.noKey").into(),
        1 => t("drift.settings.webSearch.keys.one").into(),
        many => t_with("drift.settings.webSearch.keys.other", &[("count", &many.to_string())]),
    }
}

/// `1234567` as `1,234,567`.
fn grouped(number: i64) -> String {
    let digits = number.unsigned_abs().to_string();
    let mut out = String::from(if number < 0 { "-" } else { "" });
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

fn joined(parts: Vec<String>, between: &str) -> String {
    let said: Vec<String> = parts.into_iter().filter(|part| !part.is_empty()).collect();
    said.join(between)
}

/// What a provider's keys have left together, then any that failed.
fn credit_summary(provider: &SearchProvider, checks: &[&KeyCheck]) -> String {
    let balances: Vec<i64> = checks
        .iter()
        .filter(|check| check.state == KeyState::Ok)
        .filter_map(|check| check.balance.as_ref().map(|balance| balance.left))
        .collect();
    let failing = |state: KeyState, key: &'static str| match checks.iter().filter(|check| check.state == state).count()
    {
        0 => String::new(),
        count => t_with(key, &[("count", &count.to_string())]),
    };
    let works = checks.iter().any(|check| check.state == KeyState::Ok);
    let left = match balances.is_empty() {
        false => t_with(
            "drift.settings.webSearch.credits.left",
            &[("left", &grouped(balances.iter().sum()))],
        ),
        true if works => t_with(
            "drift.settings.webSearch.credits.works",
            &[("provider", &provider.name)],
        ),
        true => String::new(),
    };
    let parts = vec![
        left,
        failing(KeyState::Refused, "drift.settings.webSearch.credits.refused"),
        failing(KeyState::RateLimited, "drift.settings.webSearch.credits.busy"),
        failing(KeyState::Failed, "drift.settings.webSearch.credits.failed"),
    ];
    joined(parts, " \u{b7} ")
}

/// One key's plan, what it has left and when that renews, or why its check failed.
fn key_result(check: &KeyCheck) -> String {
    let reason = match check.state {
        KeyState::Ok => match &check.balance {
            None => return t("drift.settings.webSearch.credits.keyWorks").into(),
            Some(balance) => {
                let left = grouped(balance.left);
                let left = match balance.total.filter(|total| *total > 0) {
                    Some(total) => t_with(
                        "drift.settings.webSearch.credits.ofTotal",
                        &[("left", &left), ("total", &grouped(total))],
                    ),
                    None => t_with("drift.settings.webSearch.credits.left", &[("left", &left)]),
                };
                let renews = balance
                    .renews
                    .as_deref()
                    .and_then(clock::iso_day)
                    .map(|date| t_with("drift.settings.webSearch.credits.renews", &[("date", &date)]));
                let parts = vec![
                    balance.plan.clone().unwrap_or_default(),
                    left,
                    renews.unwrap_or_default(),
                ];
                return joined(parts, " \u{b7} ");
            }
        },
        KeyState::Refused => "drift.settings.webSearch.credits.keyRefused",
        KeyState::RateLimited => "drift.settings.webSearch.credits.keyBusy",
        KeyState::Failed => "drift.settings.webSearch.credits.keyFailed",
    };
    joined(vec![t(reason).into(), check.error.clone().unwrap_or_default()], ": ")
}

/// A problem stands out and a spent key warns.
fn result_tone(check: &KeyCheck) -> Hsla {
    match check.state {
        KeyState::Refused | KeyState::Failed => color::danger(),
        KeyState::RateLimited => color::warn(),
        KeyState::Ok if check.balance.as_ref().is_some_and(|balance| balance.left <= 0) => color::warn(),
        KeyState::Ok => color::ink_faint(),
    }
}

fn result(check: &KeyCheck) -> AnyElement {
    div()
        .min_w_0()
        .truncate()
        .text_color(result_tone(check))
        .child(key_result(check))
        .into_any_element()
}

/// A provider as one row, its keys listed in the panel it opens; `earlier` is the order with it one place up.
fn keys_row(
    provider: &SearchProvider,
    earlier: Option<WebSearch>,
    settings: &Settings,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let web = &settings.web;
    let checks: Vec<&KeyCheck> = web
        .checks
        .iter()
        .filter(|check| check.provider == provider.id)
        .collect();
    let id = SharedString::from(format!("web-keys-{}", provider.id));
    let open = settings.unfolded.contains(&id);
    let actions = earlier.map(|chosen| {
        let says = t("drift.settings.webSearch.moveUp");
        panel::icon_button(format!("web-up-{}", provider.id), "icons/arrow-up.svg", says)
            .on_click(cx.listener(move |shell, _, _, cx| {
                cx.stop_propagation();
                shell.put_web_search(chosen.clone(), cx);
            }))
            .into_any_element()
    });
    let head = Head {
        id,
        title: provider.name.clone().into(),
        description: match checks.is_empty() {
            true => provider_note(provider),
            false => credit_summary(provider, &checks),
        }
        .into(),
        actions: actions.into_iter().collect(),
        open: provider.built_in.then_some(open),
    };
    let body = open.then(|| keys_panel(provider, &checks, web, window, cx));
    panel::disclosure(head, body, cx)
}

fn keys_panel(
    provider: &SearchProvider,
    checks: &[&KeyCheck],
    web: &Web,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let keys: Vec<AnyElement> = provider
        .keys
        .iter()
        .enumerate()
        .map(|(index, masked)| {
            let check = checks.iter().find(|check| check.index == Some(index)).copied();
            let at = (provider.id.clone(), index);
            let full = web.shown.get(&at);
            key_line(at, masked, full, check, cx)
        })
        .collect();
    let environment = checks.iter().find(|check| check.index.is_none()).map(|check| {
        panel::line()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(t("drift.settings.webSearch.credits.environment")),
            )
            .child(result(check))
    });
    div()
        .children(keys)
        .children(environment)
        .child(panel::foot(key_form(provider, window, cx)))
        .into_any_element()
}

/// A saved key by its last characters; its eye fetches and shows it in full.
fn key_line(
    (provider, index): (String, usize),
    masked: &str,
    full: Option<&String>,
    check: Option<&KeyCheck>,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let (icon, says) = match full {
        Some(_) => ("icons/eye-off.svg", "drift.settings.webSearch.hideKey"),
        None => ("icons/eye.svg", "drift.settings.webSearch.showKey"),
    };
    let text = full.cloned().unwrap_or_else(|| {
        let last = masked.trim_start_matches('.');
        format!("\u{2022}\u{2022}\u{2022}\u{2022} {last}")
    });
    let named = [("key", masked)];
    let at = provider.clone();
    let show = panel::line_button(format!("web-show-{provider}-{index}"), icon, t_with(says, &named))
        .on_click(cx.listener(move |shell, _, _, cx| shell.show_search_key(at.clone(), index, cx)));
    let says = t_with("drift.settings.webSearch.removeKey", &named);
    let remove = panel::line_button(format!("web-remove-{provider}-{index}"), "icons/trash.svg", says)
        .on_click(cx.listener(move |shell, _, _, cx| shell.remove_search_key(provider.clone(), index, cx)));
    panel::line()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .font_family(crate::design::type_::code_font())
                .child(text),
        )
        .children(check.map(result))
        .child(show)
        .child(remove)
        .into_any_element()
}

fn key_form(provider: &SearchProvider, window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    let look = Look {
        placeholder: t("drift.settings.webSearch.keyPlaceholder").into(),
        masked: true,
        ..Look::default()
    };
    let input = fields::draft(format!("web-key-{}", provider.id), &look, window, cx);
    let ready = !fields::text(&input, cx).is_empty();
    let field = fields::boxed(&input, &look);
    let provider = provider.id.clone();
    let submit: fields::Submit = Rc::new(move |shell, window, cx| {
        let key = fields::text(&input, cx);
        if !key.is_empty() {
            shell.add_search_key(provider.clone(), key, cx);
            fields::clear(&input, window, cx);
        }
    });
    let add = tools::submit_button("web-key-add", "drift.settings.webSearch.addKey", ready, &submit, cx);
    fields::form([field, add], submit, cx)
}

#[cfg(test)]
mod tests {
    use drift_engine::websearch::Balance;

    use super::*;

    fn provider() -> SearchProvider {
        SearchProvider {
            id: "tavily".into(),
            name: "Tavily".into(),
            built_in: true,
            keys: vec!["...abcd".into()],
            from_environment: false,
        }
    }

    fn check(state: KeyState, left: Option<i64>) -> KeyCheck {
        KeyCheck {
            provider: "tavily".into(),
            key: "...abcd".into(),
            index: Some(0),
            state,
            error: None,
            balance: left.map(|left| Balance {
                left,
                total: Some(2_000),
                plan: Some("Free".into()),
                renews: None,
            }),
        }
    }

    #[test]
    fn a_check_adds_up_what_keys_have_left_and_names_the_ones_that_failed() {
        let (some, more) = (check(KeyState::Ok, Some(1_200)), check(KeyState::Ok, Some(300)));
        let refused = check(KeyState::Refused, None);
        assert_eq!(
            credit_summary(&provider(), &[&some, &more, &refused]),
            "1,500 credits left \u{b7} 1 refused"
        );
        assert_eq!(key_result(&some), "Free \u{b7} 1,200 of 2,000 credits left");
        assert_eq!(key_result(&refused), "Refused");
    }

    #[test]
    fn providers_follow_the_saved_order_then_the_engines() {
        let named = |id: &str| SearchProvider {
            id: id.into(),
            ..provider()
        };
        let state = WebSearchState {
            settings: WebSearch {
                provider: "auto".into(),
                order: vec!["c".into()],
            },
            providers: vec![named("a"), named("b"), named("c")],
        };
        let ids: Vec<&str> = ordered(&state).iter().map(|provider| provider.id.as_str()).collect();
        assert_eq!(ids, ["c", "a", "b"]);
    }
}
