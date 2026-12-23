//! Usage: the plan limits of every linked provider that reports them, one block per account when it has several.

use drift_engine::api::providers::ProviderStatus;
use gpui_kit::{
    AnyElement, Context, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, div, svg,
};

use crate::app::Shell;
use crate::design::{color, control, corner_px, icon_px, px, text_px};
use crate::i18n::{t, t_with};
use crate::usage::{self, Account, Entry};

impl Shell {
    fn linked(&self) -> Vec<&ProviderStatus> {
        let mut linked: Vec<&ProviderStatus> = self.providers.iter().filter(|provider| provider.connected).collect();
        linked.sort_by(|a, b| a.name.cmp(&b.name));
        linked
    }

    pub(super) fn refresh_linked_usage(&mut self, force: bool, cx: &mut Context<Self>) {
        let linked: Vec<String> = self.linked().into_iter().map(|provider| provider.id.clone()).collect();
        for provider in linked {
            self.refresh_usage(&provider, force, cx);
        }
    }
}

pub fn render(shell: &Shell, cx: &mut Context<Shell>) -> AnyElement {
    let linked = shell.linked();
    let loading = linked
        .iter()
        .any(|provider| shell.usage.get(&provider.id).is_none_or(|entry| entry.loading));
    // Providers without plan windows answer none; they are left out rather than listed as empty.
    let reporting: Vec<AnyElement> = linked
        .iter()
        .filter_map(|provider| {
            let entry = shell.usage.get(&provider.id)?;
            entry.accounts.as_ref()?;
            Some(provider_limits(provider, entry))
        })
        .collect();
    let refresh = control::button("usage-refresh", t("drift.usage.refresh"), control::Tone::Plain);
    let refresh = match loading {
        true => control::disabled(refresh),
        false => refresh.on_click(cx.listener(|shell, _, _, cx| shell.refresh_linked_usage(true, cx))),
    };
    let empty = (reporting.is_empty() && !loading).then(|| {
        div()
            .text_size(text_px(12.))
            .text_color(color::ink_faint())
            .child(t("drift.usage.none"))
    });
    div()
        .flex()
        .flex_col()
        .gap(px(12.))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(16.))
                .child(
                    div()
                        .text_size(text_px(11.5))
                        .text_color(color::ink_faint())
                        .child(t("drift.usage.settingsDescription")),
                )
                .child(refresh),
        )
        .children(empty)
        .child(div().flex().flex_col().gap(px(8.)).children(reporting))
        .into_any_element()
}

fn provider_limits(provider: &ProviderStatus, entry: &Entry) -> AnyElement {
    let accounts = entry.accounts.as_deref().unwrap_or_default();
    let several = accounts.len() > 1;
    let head = div()
        .flex()
        .items_center()
        .gap(px(10.))
        .child(
            div()
                .flex()
                .flex_shrink_0()
                .items_center()
                .justify_center()
                .size(px(28.))
                .rounded(corner_px(8.))
                .border_1()
                .border_color(color::edge())
                .bg(color::surface())
                .child(
                    svg()
                        .path(crate::assets::provider_mark(&provider.id))
                        .size(icon_px(16.))
                        .text_color(color::ink_muted()),
                ),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(text_px(14.))
                .font_weight(FontWeight::MEDIUM)
                .child(provider.name.clone()),
        )
        .children((!several).then(|| plan_badge(accounts.first())).flatten());
    let id = format!("usage-{}", provider.id);
    let body: Vec<AnyElement> = match several {
        false => vec![usage::account_limits(&id, entry, accounts.first())],
        true => accounts
            .iter()
            .enumerate()
            .map(|(index, account)| account_block(&id, entry, account, index))
            .collect(),
    };
    div()
        .flex()
        .flex_col()
        .gap(px(10.))
        .rounded(corner_px(12.))
        .border_1()
        .border_color(color::edge())
        .bg(color::raised().opacity(0.25))
        .px(px(12.))
        .py(px(12.))
        .text_size(text_px(12.))
        .child(head)
        .children(body)
        .into_any_element()
}

fn account_block(id: &str, entry: &Entry, account: &Account, index: usize) -> AnyElement {
    let name = account.label.clone().unwrap_or_else(|| {
        t_with(
            "drift.provider.accounts.unnamed",
            &[("number", &(index + 1).to_string())],
        )
    });
    div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .border_t_1()
        .border_color(color::edge())
        .pt(px(10.))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(color::ink_muted())
                        .child(name),
                )
                .children(plan_badge(Some(account))),
        )
        .child(usage::account_limits(&format!("{id}-{index}"), entry, Some(account)))
        .into_any_element()
}

fn plan_badge(account: Option<&Account>) -> Option<impl IntoElement> {
    let plan = account?.usage.as_ref()?.plan.as_deref()?;
    Some(
        div()
            .id(SharedString::from(format!("plan-{plan}")))
            .flex_shrink_0()
            .rounded_full()
            .border_1()
            .border_color(color::edge())
            .px(px(8.))
            .py(px(2.))
            .text_size(text_px(10.9))
            .text_color(color::ink_muted())
            .child(usage::plan_label(plan)),
    )
}
