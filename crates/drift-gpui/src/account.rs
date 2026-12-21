//! `/account`: the chat uses one of its provider's accounts while that has usage left, or `auto` hands it back to
//! the order set in Settings. A chat that has sent nothing yet keeps the pick for its first prompt.

use drift_engine::api::provider_accounts::ProviderAccount;
use drift_engine::event::{Event, SwitchReason};
use gpui_kit::Context;

use crate::app::Shell;
use crate::i18n::{t, t_with};
use crate::slash::{Command, Preset};

const AUTO: &str = "auto";

/// The account picked for the chat the next prompt starts, with its provider.
pub struct DraftAccount {
    pub provider: String,
    pub account: String,
}

/// An account and the name it goes by: its label, else its place in the order.
fn named(accounts: &[ProviderAccount]) -> Vec<(&ProviderAccount, String)> {
    accounts
        .iter()
        .enumerate()
        .map(|(index, account)| {
            let name = account.label.clone().unwrap_or_else(|| {
                t_with(
                    "drift.provider.accounts.unnamed",
                    &[("number", &(index + 1).to_string())],
                )
            });
            (account, name)
        })
        .collect()
}

impl Shell {
    /// The chat's model's provider and its accounts; a new chat's model is the composer's.
    fn chat_accounts(&self, session: Option<&str>) -> Option<(String, &[ProviderAccount])> {
        let provider = self.choice(session).model?.provider;
        let known = self.providers.iter().find(|known| known.id == provider)?;
        Some((provider, known.accounts.as_slice()))
    }

    /// The account the chat is set to: its own, or for a chat that has sent nothing yet, the one picked for it.
    fn pinned_account(&self, session: Option<&str>, provider: &str) -> Option<String> {
        match session {
            Some(id) => self.session(id).and_then(|session| session.account.clone()),
            None => self
                .draft_account
                .as_ref()
                .filter(|draft| draft.provider == provider)
                .map(|draft| draft.account.clone()),
        }
    }

    /// `/account`, offered only where there is more than one account to choose from.
    pub fn account_command(&self, session: Option<&str>) -> Option<Command> {
        let (provider, accounts) = self.chat_accounts(session)?;
        if accounts.len() < 2 {
            return None;
        }
        let pinned = self.pinned_account(session, &provider);
        let in_use = |on: bool| match on {
            true => format!("{} ", t("drift.slash.account.current")),
            false => String::new(),
        };
        let named = named(accounts);
        let auto = Preset {
            value: AUTO.into(),
            label: t("drift.slash.account.auto").into(),
            description: in_use(!accounts.iter().any(|account| Some(&account.id) == pinned.as_ref()))
                + t("drift.slash.account.autoHint"),
            execute: true,
        };
        let each = named.iter().map(|(account, name)| {
            let cyber = match account.cyber_verified {
                true => format!("{}. ", t("drift.provider.accounts.cyberVerified")),
                false => String::new(),
            };
            // A label two accounts share would pick the first of them, so those go by id.
            let shared = named.iter().filter(|(_, other)| other == name).count() > 1;
            Preset {
                value: if shared { account.id.clone() } else { name.clone() },
                label: name.clone(),
                description: in_use(Some(&account.id) == pinned.as_ref())
                    + &cyber
                    + t("drift.slash.account.pinnedHint"),
                execute: true,
            }
        });
        Some(Command {
            usage: Some("[auto|<account>]".into()),
            presets: std::iter::once(auto).chain(each).collect(),
            ..Command::builtin("account", "drift.slash.account", false)
        })
    }

    /// Sets the chat to the account named by its label, number or id; `auto` hands it back to the account order.
    pub fn set_chat_account(&mut self, session: Option<String>, args: &str, cx: &mut Context<Self>) {
        let Some((provider, accounts)) = self.chat_accounts(session.as_deref()) else {
            return;
        };
        let wanted = args.trim().to_lowercase();
        let chosen = match wanted.as_str() {
            "" | AUTO => None,
            _ => {
                let found = named(accounts)
                    .into_iter()
                    .enumerate()
                    .find(|(index, (account, name))| {
                        name.to_lowercase() == wanted
                            || account.id.to_lowercase() == wanted
                            || (index + 1).to_string() == wanted
                    });
                let Some((_, (account, name))) = found else {
                    let provider = self.provider_display(&provider);
                    let said = t_with(
                        "drift.slash.account.unknown",
                        &[("name", args.trim()), ("provider", &provider)],
                    );
                    return self.inform(said, cx);
                };
                Some((account.id.clone(), name))
            }
        };
        let said = match &chosen {
            Some((_, name)) => t_with("drift.slash.account.set", &[("account", name)]),
            None => t("drift.slash.account.cleared").into(),
        };
        let account = chosen.map(|(id, _)| id);
        let Some(session) = session else {
            self.draft_account = account.map(|account| DraftAccount { provider, account });
            return self.inform(said, cx);
        };
        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            let set = client.set_account(&session, account).await;
            this.update(cx, |this, cx| match set {
                Ok(session) => {
                    this.put_session(&session);
                    this.inform(said, cx);
                }
                Err(error) => this.fail(&error, cx),
            })
            .ok();
        })
        .detach();
    }

    /// Keeps the usage an account reports, and says when a turn moved to another account or speed; false for others.
    pub fn apply_provider_event(&mut self, event: &Event, cx: &mut Context<Self>) -> bool {
        match event {
            Event::ProviderLimits {
                provider,
                account,
                limits,
            } => {
                let entry = (self.providers.iter_mut())
                    .filter(|known| known.id == *provider)
                    .flat_map(|known| known.accounts.iter_mut())
                    .find(|entry| entry.id == *account);
                if let Some(entry) = entry {
                    entry.limits = Some(limits.clone());
                }
                cx.notify();
            }
            Event::ProviderSlowed { provider, ultra, .. } => {
                let key = match ultra {
                    true => "drift.provider.slowedUltra",
                    false => "drift.provider.slowed",
                };
                let said = format!("{}: {}", self.provider_display(provider), t(key));
                self.inform(said, cx);
            }
            Event::ProviderSwitched {
                provider,
                label,
                position,
                reason,
                ..
            } => {
                let provider = self.provider_display(provider);
                let account = label
                    .clone()
                    .unwrap_or_else(|| t_with("drift.provider.accounts.unnamed", &[("number", &position.to_string())]));
                let key = match reason {
                    SwitchReason::Limit => "drift.provider.accounts.switched",
                    SwitchReason::Reset => "drift.provider.accounts.returned",
                    SwitchReason::Model => "drift.provider.accounts.switchedForModel",
                    SwitchReason::Refusal => "drift.provider.accounts.switchedForRefusal",
                };
                let said = t_with(key, &[("account", &account), ("provider", &provider)]);
                self.inform(format!("{provider}: {said}"), cx);
            }
            _ => return false,
        }
        true
    }

    fn provider_display(&self, provider: &str) -> String {
        self.providers
            .iter()
            .find(|known| known.id == provider)
            .map_or_else(|| provider.to_string(), |known| known.name.clone())
    }

    /// The account picked for a new chat, when its model is that account's provider's; it is used once.
    pub fn take_draft_account(&mut self, provider: Option<&str>) -> Option<String> {
        let draft = self.draft_account.take()?;
        (Some(draft.provider.as_str()) == provider).then_some(draft.account)
    }
}
