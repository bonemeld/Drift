//! Plan usage by provider and account, as the engine reports it, and how it is drawn: one bar per window, amber
//! from 70% and red from 90%.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use drift_engine::llm::usage::{AccountUsage, ProviderUsage, UsageStatus, UsageWindow, WindowKind};
use gpui_kit::{
    AnyElement, Context, FontWeight, Hsla, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    Styled as _, div, px, relative,
};

use crate::app::Shell;
use crate::design::{color, control};
use crate::i18n::{t, t_with};

/// Plan usage moves slowly and the endpoints are private, so it is never asked for more often than this.
const FRESH: Duration = Duration::from_secs(60);
const WARN_PERCENT: f64 = 70.;
const DANGER_PERCENT: f64 = 90.;
const MINUTE_MS: i64 = 60_000;
const HOUR_MS: i64 = 60 * MINUTE_MS;
const DAY_MS: i64 = 24 * HOUR_MS;

/// One account's usage; `failed` when its last request failed, keeping the usage it showed before.
#[derive(Clone)]
pub struct Account {
    pub key: String,
    pub label: Option<String>,
    pub usage: Option<ProviderUsage>,
    pub failed: bool,
}

/// A provider's accounts in use order; `accounts` is `None` when the provider reports no plan usage.
#[derive(Clone, Default)]
pub struct Entry {
    pub accounts: Option<Vec<Account>>,
    pub failed: bool,
    pub loading: bool,
    fetched: Option<Instant>,
}

#[derive(Default)]
pub struct Usage {
    entries: HashMap<String, Entry>,
}

impl Usage {
    pub fn get(&self, provider: &str) -> Option<&Entry> {
        self.entries.get(provider)
    }
}

impl Shell {
    /// Asks for `provider`'s usage unless it is being asked for, or was within the last minute and `force` is off.
    pub fn refresh_usage(&mut self, provider: &str, force: bool, cx: &mut Context<Self>) {
        let entry = self.usage.entries.entry(provider.to_string()).or_default();
        let fresh = entry.fetched.is_some_and(|at| at.elapsed() < FRESH);
        if entry.loading || (fresh && !force) {
            return;
        }
        entry.loading = true;
        cx.notify();
        let (client, provider) = (self.client.clone(), provider.to_string());
        cx.spawn(async move |this, cx| {
            let reported = client.provider_usage(&provider).await;
            this.update(cx, |this, cx| {
                let entry = this.usage.entries.entry(provider).or_default();
                match reported {
                    Ok(reported) => {
                        entry.accounts = reported.map(|reported| merged(reported, entry.accounts.as_deref()));
                        entry.failed = false;
                    }
                    Err(_) => entry.failed = true,
                }
                entry.loading = false;
                entry.fetched = Some(Instant::now());
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
}

/// An account whose request failed keeps the usage it showed before.
fn merged(reported: Vec<AccountUsage>, before: Option<&[Account]>) -> Vec<Account> {
    reported
        .into_iter()
        .map(|account| {
            let failed = account.usage.is_none();
            let usage = account.usage.or_else(|| {
                before
                    .and_then(|before| before.iter().find(|old| old.key == account.key))
                    .and_then(|old| old.usage.clone())
            });
            Account {
                key: account.key,
                label: account.label,
                usage,
                failed,
            }
        })
        .collect()
}

fn has_room(account: &Account) -> bool {
    account.usage.as_ref().is_some_and(|usage| {
        usage.status == UsageStatus::Ok && usage.windows.iter().all(|window| window.used_percent < 100.)
    })
}

/// Usage that says the account cannot take a turn; unknown usage does not.
fn spent(account: &Account) -> bool {
    account.usage.is_some() && !has_room(account)
}

/// The account the chat's next turn would use, as the engine picks it: the pinned one while it has usage left, else
/// the one the chat is on while it has, else the first with usage left, else the one the chat is on, else the first.
pub fn active_account<'a>(entry: &'a Entry, pinned: Option<&str>, last: Option<&str>) -> Option<&'a Account> {
    let accounts = entry.accounts.as_deref().unwrap_or_default();
    let named = |key: Option<&str>| key.and_then(|key| accounts.iter().find(|account| account.key == key));
    [named(pinned), named(last)]
        .into_iter()
        .flatten()
        .find(|account| !spent(account))
        .or_else(|| accounts.iter().find(|account| has_room(account)))
        .or_else(|| named(last))
        .or_else(|| accounts.first())
}

pub fn tone(percent: f64) -> Hsla {
    match percent {
        percent if percent >= DANGER_PERCENT => color::danger(),
        percent if percent >= WARN_PERCENT => color::warn(),
        _ => color::accent(),
    }
}

fn window_label(window: &UsageWindow) -> String {
    match (window.kind, window.label.as_deref()) {
        (WindowKind::Session, _) => t("drift.usage.session").into(),
        (WindowKind::Weekly, Some(model)) => t_with("drift.usage.weeklyModel", &[("model", model)]),
        (WindowKind::Weekly, None) => t("drift.usage.weekly").into(),
        (WindowKind::Period, _) => t("drift.usage.period").into(),
        (WindowKind::Monthly, Some("premium")) => t("drift.usage.premium").into(),
        (WindowKind::Monthly, Some("chat")) => t("drift.usage.chat").into(),
        (WindowKind::Monthly, _) => t("drift.usage.monthly").into(),
    }
}

/// How long until `resets_at`, in ms since 1970, as `Resets in 2 hr 5 min`.
pub fn reset_label(resets_at: Option<i64>, now: i64) -> String {
    let Some(resets_at) = resets_at else {
        return String::new();
    };
    let left = resets_at - now;
    let number = |value: i64| value.to_string();
    match left {
        ..=0 => t("drift.usage.resetsSoon").into(),
        1..HOUR_MS => t_with(
            "drift.usage.resetsInMinutes",
            &[(
                "minutes",
                &number((left as f64 / MINUTE_MS as f64).round().max(1.) as i64),
            )],
        ),
        HOUR_MS..DAY_MS => t_with(
            "drift.usage.resetsInHours",
            &[
                ("hours", &number(left / HOUR_MS)),
                (
                    "minutes",
                    &number(((left % HOUR_MS) as f64 / MINUTE_MS as f64).round() as i64),
                ),
            ],
        ),
        _ => t_with(
            "drift.usage.resetsInDays",
            &[
                ("days", &number(left / DAY_MS)),
                ("hours", &number(left % DAY_MS / HOUR_MS)),
            ],
        ),
    }
}

pub fn plan_label(plan: &str) -> String {
    let mut letters = plan.chars();
    letters
        .next()
        .map_or_else(String::new, |first| first.to_uppercase().chain(letters).collect())
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_millis() as i64)
}

/// What to say in place of an account's windows while they load, or when there are none.
fn message(entry: &Entry, account: Option<&Account>) -> Option<&'static str> {
    let usage = account.and_then(|account| account.usage.as_ref());
    let Some(usage) = usage else {
        if entry.loading {
            return Some("drift.usage.loading");
        }
        return Some(match account.is_some_and(|account| account.failed) {
            true => "drift.usage.failed",
            false => "drift.usage.empty",
        });
    };
    match usage.status {
        UsageStatus::Expired => Some("drift.usage.expired"),
        UsageStatus::Unsubscribed => Some("drift.usage.unsubscribed"),
        UsageStatus::Ok if usage.windows.is_empty() => Some("drift.usage.empty"),
        UsageStatus::Ok => None,
    }
}

/// One account's windows, or what to say instead.
pub fn account_limits(id: &str, entry: &Entry, account: Option<&Account>) -> AnyElement {
    if let Some(said) = message(entry, account) {
        return div().text_color(color::ink_faint()).child(t(said)).into_any_element();
    }
    let windows = account
        .and_then(|account| account.usage.as_ref())
        .map_or(&[][..], |usage| &usage.windows);
    let now = now_ms();
    div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .children(
            windows
                .iter()
                .enumerate()
                .map(|(index, window)| limit_row(SharedString::from(format!("{id}-{index}")), window, now)),
        )
        .into_any_element()
}

/// A window's name, when it resets, how much is used, and a bar.
pub fn limit_row(id: SharedString, window: &UsageWindow, now: i64) -> impl IntoElement {
    let percent = window.used_percent;
    let reset = div().child(reset_label(window.resets_at, now));
    let reset = match window.resets_at {
        Some(at) => control::hinted(
            reset.id(id),
            t_with("drift.usage.resetsAt", &[("time", &crate::clock::date_and_time(at))]),
        )
        .into_any_element(),
        None => reset.into_any_element(),
    };
    div()
        .flex()
        .flex_col()
        .gap(px(4.))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.))
                .child(
                    div()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(color::ink())
                        .child(window_label(window)),
                )
                .child(
                    div()
                        .flex()
                        .flex_shrink_0()
                        .items_center()
                        .gap(px(8.))
                        .text_color(color::ink_faint())
                        .child(reset)
                        .child(div().text_color(color::ink()).child(format!("{}%", percent.round()))),
                ),
        )
        .child(
            div()
                .h(px(6.))
                .w_full()
                .rounded_full()
                .overflow_hidden()
                .bg(color::edge_strong())
                .child(
                    div()
                        .h_full()
                        .rounded_full()
                        .w(relative((percent / 100.) as f32))
                        .bg(tone(percent)),
                ),
        )
}

#[cfg(test)]
mod tests {
    use super::{DAY_MS, HOUR_MS, MINUTE_MS, plan_label, reset_label};

    #[test]
    fn resets_read_in_the_largest_units() {
        assert_eq!(reset_label(None, 0), "");
        assert_eq!(reset_label(Some(0), 5), "Resetting now");
        assert_eq!(reset_label(Some(20 * MINUTE_MS), 0), "Resets in 20 min");
        assert_eq!(
            reset_label(Some(2 * HOUR_MS + 5 * MINUTE_MS), 0),
            "Resets in 2 hr 5 min"
        );
        assert_eq!(reset_label(Some(3 * DAY_MS + 4 * HOUR_MS), 0), "Resets in 3 d 4 hr");
        assert_eq!(plan_label("pro"), "Pro");
    }
}
