//! How much of a plan is used.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

#[derive(Serialize, Deserialize, ToSchema, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum WindowKind {
    Session,
    Weekly,
    Monthly,
    Period,
}

#[derive(Serialize, Deserialize, ToSchema, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct UsageWindow {
    pub kind: WindowKind,
    pub label: Option<String>,
    pub used_percent: f64,
    pub resets_at: Option<i64>,
}

#[derive(Serialize, Deserialize, ToSchema, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum UsageStatus {
    Ok,
    Expired,
    Unsubscribed,
}

#[derive(Serialize, Deserialize, ToSchema, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ProviderUsage {
    pub status: UsageStatus,
    pub plan: Option<String>,
    pub windows: Vec<UsageWindow>,
}

/// One account's plan usage; `usage` is `None` when its request failed, so the UI keeps what it last showed.
#[derive(Serialize, Deserialize, ToSchema, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AccountUsage {
    pub key: String,
    pub label: Option<String>,
    pub usage: Option<ProviderUsage>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Limits {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub five_hour: Option<Window>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub weekly: Option<Window>,
    /// The plan's usage is spent until then, in ms; requests before it are refused or paid for with credits.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spent_until: Option<i64>,
    /// A Claude subscription past its limits is drawing on paid extra usage, where its cache keeps five minutes.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub overage: bool,
}

impl Limits {
    /// When usage is spent as of `now`; `None` while the account can still be used.
    pub fn spent_at(&self, now: i64) -> Option<i64> {
        self.spent_until.filter(|until| *until > now)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Window {
    pub used_percent: f64,
    /// In ms.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resets_at: Option<i64>,
}
