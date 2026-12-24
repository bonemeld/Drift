//! Providers, their keys, sign-ins and accounts.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::catalog::{Model, ProviderFamily};
use crate::usage::Limits;

/// A catalog provider plus whether the engine can currently talk to it.
#[derive(Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ProviderStatus {
    pub id: String,
    pub name: String,
    pub connected: bool,
    /// `keychain`, `env` or absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub credential: Option<String>,
    /// Stored credentials in the order they are used; sign-ins take turns as each reaches its limit.
    pub accounts: Vec<ProviderAccount>,
    pub models: BTreeMap<String, Model>,
    /// Its maker's other routes share this, so settings shows them as one provider.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub family: Option<ProviderFamily>,
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ApiKeyBody {
    pub key: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum OAuthMode {
    /// Claude Pro or Max.
    Max,
    /// Anthropic Console.
    Console,
    /// ChatGPT Plus, Pro or Team through Codex.
    Chatgpt,
    /// A SuperGrok subscription, signed in with a code entered in any browser.
    Supergrok,
    /// Google AI Pro or Ultra through Antigravity's sign-in.
    Antigravity,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct OAuthStartBody {
    pub mode: OAuthMode,
}

#[derive(Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct OAuthStarted {
    /// Open this in a browser.
    pub url: String,
    pub state: String,
    /// `code`: the user pastes what the callback page shows. `auto`: the engine catches the callback itself.
    pub method: String,
    /// For a device sign-in, what the user enters on the page `url` opens.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user_code: Option<String>,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct OAuthFinishBody {
    /// For `code` flows: `code#state`, the callback URL, or its query string. Empty for `auto` flows.
    #[serde(default)]
    pub input: String,
    /// The `state` from `startOAuth`; required for `auto` flows.
    #[serde(default)]
    pub state: Option<String>,
}

/// One stored credential of a provider, in the order the engine uses them.
#[derive(Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ProviderAccount {
    pub id: String,
    /// What the user named it, else the email it signed in with.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// A subscription sign-in, which takes turns with the provider's others; else an API key.
    pub signed_in: bool,
    /// What it last reported of its subscription's usage; absent until it has answered a request.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limits: Option<Limits>,
    /// The user says it is in its provider's cyber program; after a cyber refusal only such accounts are tried.
    pub cyber_verified: bool,
    /// An API key that pays only for Fast mode, taken before the sign-ins for Fast models and never for others.
    pub fast_only: bool,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct AccountOrderBody {
    /// Every account id, first used first.
    pub order: Vec<String>,
}

#[derive(Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AccountChangeBody {
    /// A new name; empty clears it. Left out, the name stays.
    #[serde(default)]
    pub label: Option<String>,
    /// Whether it is in its provider's cyber program. Left out, it stays as it is.
    #[serde(default)]
    pub cyber_verified: Option<bool>,
    /// Whether an Anthropic API key pays for Fast mode alone. Left out, it stays as it is.
    #[serde(default)]
    pub fast_only: Option<bool>,
}
