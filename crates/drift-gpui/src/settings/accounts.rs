//! A provider's sign-ins and API keys, first used first; Drift moves on to the next when one reaches its usage
//! limit. Each is renamed, moved, marked cyber verified or Fast mode only, or signed out on its own.

use drift_engine::api::provider_accounts::{AccountChangeBody, ProviderAccount};
use drift_engine::api::providers::ProviderStatus;
use drift_engine::llm::usage::{UsageWindow, WindowKind};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::{
    AnyElement, AppContext as _, Context, Div, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, Stateful, StatefulInteractiveElement as _, Styled as _, Window, div, prelude::FluentBuilder as _,
    svg,
};

use super::providers::Tone;
use crate::app::Shell;
use crate::design::{color, control, corner_px, icon_px, px, text_px};
use crate::engine::Error;
use crate::i18n::{t, t_with};

/// What an account button does when pressed.
type Action = Box<dyn Fn(&mut Shell, &mut Window, &mut Context<Shell>)>;

pub struct Accounts {
    busy: bool,
    /// The account being renamed, by id.
    pub editing: Option<String>,
    draft: Entity<InputState>,
}

impl Accounts {
    pub fn new(window: &mut Window, cx: &mut Context<Shell>) -> Self {
        let draft = cx.new(|cx| InputState::new(window, cx).placeholder(t("drift.provider.accounts.namePlaceholder")));
        cx.subscribe_in(&draft, window, |shell, _, event: &InputEvent, _, cx| {
            if let InputEvent::PressEnter { .. } = event {
                shell.finish_account_rename(cx);
            }
        })
        .detach();
        Self {
            busy: false,
            editing: None,
            draft,
        }
    }
}

/// What an account change asks of the engine.
enum Change {
    Order(Vec<String>),
    Patch(String, AccountChangeBody),
    Remove(String),
}

impl Shell {
    fn accounts_state(&mut self) -> Option<&mut Accounts> {
        self.providers_state().map(|providers| &mut providers.connect.accounts)
    }

    /// Runs one account change; the engine says the catalog changed and the list is read again.
    fn change_accounts(&mut self, provider: String, change: Change, done: Option<String>, cx: &mut Context<Self>) {
        let Some(accounts) = self.accounts_state() else { return };
        accounts.busy = true;
        cx.notify();
        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            let changed: Result<(), Error> = match &change {
                Change::Order(order) => client.reorder_accounts(&provider, order.clone()).await,
                Change::Patch(account, body) => client.change_account(&provider, account, body).await,
                Change::Remove(account) => client.remove_account(&provider, account).await,
            };
            this.update(cx, |this, cx| {
                let renamed = matches!(&change, Change::Patch(_, body) if body.label.is_some());
                if let Some(accounts) = this.accounts_state() {
                    accounts.busy = false;
                    if renamed && changed.is_ok() {
                        accounts.editing = None;
                    }
                }
                match (changed, done) {
                    (Err(_), _) => {
                        let name = this.provider_name(&provider);
                        let said = t_with("drift.provider.accounts.failed", &[("provider", &name)]);
                        this.provider_notice(Tone::Error, said, cx);
                    }
                    (Ok(()), Some(said)) => this.provider_notice(Tone::Success, said, cx),
                    (Ok(()), None) => cx.notify(),
                }
            })
            .ok();
        })
        .detach();
    }

    fn move_account(&mut self, provider: &str, index: usize, up: bool, cx: &mut Context<Self>) {
        let Some(known) = self.providers.iter().find(|known| known.id == provider) else {
            return;
        };
        let mut order: Vec<String> = known.accounts.iter().map(|account| account.id.clone()).collect();
        let other = if up { index.checked_sub(1) } else { Some(index + 1) };
        let Some(other) = other.filter(|other| *other < order.len()) else {
            return;
        };
        order.swap(index, other);
        self.change_accounts(provider.to_string(), Change::Order(order), None, cx);
    }

    fn start_account_rename(&mut self, id: String, label: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(accounts) = self.accounts_state() else { return };
        accounts.editing = Some(id);
        accounts.draft.update(cx, |draft, cx| {
            draft.set_value(label, window, cx);
            draft.focus(window, cx);
        });
        cx.notify();
    }

    fn finish_account_rename(&mut self, cx: &mut Context<Self>) {
        let Some(provider) = self.open_provider() else {
            return;
        };
        let Some(accounts) = self.accounts_state() else { return };
        let Some(account) = accounts.editing.clone() else {
            return;
        };
        let label = accounts.draft.read(cx).value().trim().to_string();
        let body = AccountChangeBody {
            label: Some(label),
            ..Default::default()
        };
        self.change_accounts(provider, Change::Patch(account, body), None, cx);
    }
}

/// The account's name: what the user called it, else its number among the provider's.
fn name(account: &ProviderAccount, index: usize) -> String {
    account.label.clone().unwrap_or_else(|| {
        let key = match account.signed_in {
            true => "drift.provider.accounts.unnamed",
            false => "drift.provider.accounts.unnamedKey",
        };
        t_with(key, &[("number", &(index + 1).to_string())])
    })
}

pub fn render(accounts: &Accounts, provider: &ProviderStatus, cx: &mut Context<Shell>) -> AnyElement {
    let rows = provider
        .accounts
        .iter()
        .enumerate()
        .map(|(index, account)| account_row(accounts, provider, account, index, cx));
    div()
        .flex()
        .flex_col()
        .gap(px(6.))
        .child(
            div()
                .text_size(text_px(10.9))
                .text_color(color::ink_faint())
                .child(t("drift.provider.accounts.title").to_uppercase()),
        )
        .children(rows)
        .child(
            div()
                .text_size(text_px(12.))
                .text_color(color::ink_faint())
                .child(t("drift.provider.accounts.hint")),
        )
        .into_any_element()
}

fn icon_button(id: SharedString, icon: &'static str, hint: SharedString, on: bool) -> Stateful<Div> {
    let ink = if on { color::ok() } else { color::ink_muted() };
    let button = div()
        .id(id)
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .size(px(28.))
        .rounded(corner_px(6.))
        .border_1()
        .border_color(if on { color::ok().opacity(0.4) } else { color::edge() })
        .cursor_pointer()
        .hover(|button| button.text_color(color::ink()))
        .child(svg().path(icon).size(icon_px(14.)).text_color(ink));
    control::hinted(button, hint)
}

fn badge(text: SharedString, ink: gpui_kit::Hsla, tinted: bool) -> impl IntoElement {
    div()
        .flex_shrink_0()
        .rounded_full()
        .border_1()
        .border_color(if tinted { ink.opacity(0.35) } else { color::edge() })
        .when(tinted, |badge| badge.bg(ink.opacity(0.1)))
        .px(px(8.))
        .py(px(2.))
        .text_size(text_px(10.9))
        .text_color(ink)
        .child(text)
}

fn account_row(
    accounts: &Accounts,
    provider: &ProviderStatus,
    account: &ProviderAccount,
    index: usize,
    cx: &mut Context<Shell>,
) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .rounded(corner_px(6.))
        .border_1()
        .border_color(color::edge())
        .bg(color::overlay().opacity(0.35))
        .px(px(10.))
        .py(px(6.))
        .child(account_header(accounts, provider, account, index, cx))
        .children(account_usage(account))
        .into_any_element()
}

fn account_header(
    accounts: &Accounts,
    provider: &ProviderStatus,
    account: &ProviderAccount,
    index: usize,
    cx: &mut Context<Shell>,
) -> impl IntoElement {
    let editing = accounts.editing.as_deref() == Some(account.id.as_str());
    let several = provider.accounts.len() > 1;
    let anthropic = provider.id == "anthropic";
    let key = |what: &str| SharedString::from(format!("account-{what}-{}", account.id));
    let title = match editing {
        true => div()
            .flex_1()
            .min_w_0()
            .text_size(text_px(14.))
            .child(Input::new(&accounts.draft))
            .into_any_element(),
        false => div()
            .flex_1()
            .min_w_0()
            .truncate()
            .text_size(text_px(14.))
            .child(name(account, index))
            .into_any_element(),
    };
    let kind = (!account.signed_in).then(|| {
        let label = match account.fast_only {
            true => t("drift.provider.accounts.fastOnly"),
            false => t("drift.provider.accounts.apiKey"),
        };
        badge(label.into(), color::ink_muted(), false)
    });
    let in_use = (index == 0 && several).then(|| badge(t("drift.provider.accounts.inUse").into(), color::ok(), true));
    let busy = accounts.busy;
    let act = |button: Stateful<Div>, run: Action| match busy {
        true => control::disabled(button),
        false => button.on_click(cx.listener(move |shell, _, window, cx| run(shell, window, cx))),
    };
    let rename = match editing {
        true => act(
            icon_button(key("save"), "icons/check.svg", t("common.save").into(), false),
            Box::new(|shell, _, cx| shell.finish_account_rename(cx)),
        ),
        false => {
            let (id, label) = (account.id.clone(), account.label.clone().unwrap_or_default());
            act(
                icon_button(
                    key("rename"),
                    "icons/square-pen.svg",
                    t("drift.provider.accounts.rename").into(),
                    false,
                ),
                Box::new(move |shell, window, cx| shell.start_account_rename(id.clone(), label.clone(), window, cx)),
            )
        }
    };
    let (id, account_id) = (provider.id.clone(), account.id.clone());
    let patch = move |body: AccountChangeBody| {
        let (id, account_id) = (id.clone(), account_id.clone());
        Box::new(move |shell: &mut Shell, _: &mut Window, cx: &mut Context<Shell>| {
            let body = AccountChangeBody {
                label: body.label.clone(),
                cyber_verified: body.cyber_verified,
                fast_only: body.fast_only,
            };
            shell.change_accounts(id.clone(), Change::Patch(account_id.clone(), body), None, cx)
        }) as Action
    };
    let cyber = anthropic.then(|| {
        let hint = format!(
            "{}: {}",
            t("drift.provider.accounts.cyberVerified"),
            t("drift.provider.accounts.cyberVerifiedHint")
        );
        let body = AccountChangeBody {
            cyber_verified: Some(!account.cyber_verified),
            ..Default::default()
        };
        act(
            icon_button(
                key("cyber"),
                "icons/shield-check.svg",
                hint.into(),
                account.cyber_verified,
            ),
            patch(body),
        )
    });
    let fast = (anthropic && !account.signed_in).then(|| {
        let hint = format!(
            "{}: {}",
            t("drift.provider.accounts.fastOnly"),
            t("drift.provider.accounts.fastOnlyHint")
        );
        let body = AccountChangeBody {
            fast_only: Some(!account.fast_only),
            ..Default::default()
        };
        act(
            icon_button(key("fast"), "icons/zap.svg", hint.into(), account.fast_only),
            patch(body),
        )
    });
    let moves = several.then(|| {
        let last = provider.accounts.len() - 1;
        [
            (true, "icons/arrow-up.svg", "drift.provider.accounts.moveUp", index == 0),
            (
                false,
                "icons/arrow-down.svg",
                "drift.provider.accounts.moveDown",
                index == last,
            ),
        ]
        .map(|(up, icon, hint, edge)| {
            let button = icon_button(key(hint), icon, t(hint).into(), false);
            let id = provider.id.clone();
            match edge || busy {
                true => control::disabled(button),
                false => button.on_click(cx.listener(move |shell, _, _, cx| shell.move_account(&id, index, up, cx))),
            }
        })
    });
    let removed = t_with("drift.provider.accounts.removed", &[("account", &name(account, index))]);
    let (id, account_id) = (provider.id.clone(), account.id.clone());
    let remove = div()
        .id(key("remove"))
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .size(px(28.))
        .rounded(corner_px(6.))
        .border_1()
        .border_color(color::danger().opacity(0.4))
        .cursor_pointer()
        .hover(|button| button.bg(color::danger().opacity(0.1)))
        .child(
            svg()
                .path("icons/trash.svg")
                .size(icon_px(14.))
                .text_color(color::danger()),
        );
    let remove = control::hinted(remove, t("drift.provider.accounts.remove"));
    let remove = act(
        remove,
        Box::new(move |shell, _, cx| {
            shell.change_accounts(
                id.clone(),
                Change::Remove(account_id.clone()),
                Some(removed.clone()),
                cx,
            )
        }),
    );
    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .child(title)
        .children(kind)
        .children(in_use)
        .child(rename)
        .children(cyber)
        .children(fast)
        .children(moves.into_iter().flatten())
        .child(remove)
}

/// The usage windows an account last reported, and whether it is at its limit; nothing until it has answered.
fn account_usage(account: &ProviderAccount) -> Option<AnyElement> {
    let limits = account.limits.as_ref()?;
    let now = crate::clock::now_ms();
    let spent = limits.spent_until.filter(|until| *until > now);
    let windows: Vec<UsageWindow> = [
        (WindowKind::Session, limits.five_hour),
        (WindowKind::Weekly, limits.weekly),
    ]
    .into_iter()
    .filter_map(|(kind, window)| {
        window.map(|window| UsageWindow {
            kind,
            label: None,
            used_percent: window.used_percent,
            resets_at: window.resets_at,
        })
    })
    .collect();
    if windows.is_empty() && spent.is_none() {
        return None;
    }
    let spent = spent.map(|until| {
        let reset = crate::usage::reset_label(Some(until), now);
        div()
            .text_color(color::warn())
            .child(t_with("drift.provider.accounts.spent", &[("reset", &reset)]))
    });
    let rows = windows.iter().enumerate().map(|(index, window)| {
        crate::usage::limit_row(
            SharedString::from(format!("account-limit-{}-{index}", account.id)),
            window,
            now,
        )
    });
    Some(
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .text_size(text_px(12.))
            .children(spent)
            .children(rows)
            .into_any_element(),
    )
}
