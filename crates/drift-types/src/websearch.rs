//! Web search: its providers, their keys and what is left on them.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// Settings > Web search, kept by the engine.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", default)]
pub struct WebSearch {
    /// A provider's id, `auto` (the first that can answer, in `order`) or `off`, which removes the tool.
    pub provider: String,
    /// The providers `auto` tries, in turn; ones left out follow in their own order.
    pub order: Vec<String>,
}

impl Default for WebSearch {
    fn default() -> Self {
        Self {
            provider: "auto".into(),
            order: Vec::new(),
        }
    }
}

/// A provider as Settings lists it.
#[derive(Clone, Debug, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SearchProvider {
    pub id: String,
    pub name: String,
    /// Built in, so it takes keys; a plugin's brings its own.
    pub built_in: bool,
    /// Keys saved for it, shown by their last four characters.
    pub keys: Vec<String>,
    /// Whether a key is found in the environment instead.
    pub from_environment: bool,
}

/// How a key answered a check.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum KeyState {
    Ok,
    Refused,
    RateLimited,
    Failed,
}

/// What a provider says a key can still spend.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Balance {
    pub left: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plan: Option<String>,
    /// When the plan's credits renew, as the provider wrote it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub renews: Option<String>,
}

/// One key's check; Exa tells a plain key only that it works, so its balance is absent.
#[derive(Clone, Debug, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct KeyCheck {
    pub provider: String,
    /// The key by its last four characters.
    pub key: String,
    /// Its place among the keys saved in Settings; absent for the environment's key.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub index: Option<usize>,
    pub state: KeyState,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub balance: Option<Balance>,
}
